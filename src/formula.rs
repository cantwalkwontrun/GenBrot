use num_complex::Complex64;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, Ordering},
};

pub const MAX_FORMULA_ZOOM: f64 = 10.0;
pub const ESCAPE_RADIUS: std::ops::RangeInclusive<f64> = 0.25..=1024.0;
pub const PARAMETER_LIMIT: f64 = 1_000_000.0;
const MAX_PARAMETERS: usize = 8;
pub const MAX_EXPRESSION_BYTES: usize = 1024;
const MAX_OPERATIONS: usize = 128;
const MAX_DEPTH: usize = 40;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
}

impl Parameter {
    fn new(name: String, value: f64) -> Self {
        Self {
            name,
            value,
            min: -2.0,
            max: 2.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FormulaSettings {
    pub seed: String,
    pub recurrence: String,
    pub escape_radius: f64,
    pub parameters: Vec<Parameter>,
}

impl FormulaSettings {
    pub fn compile(&mut self) -> Result<Arc<Program>, String> {
        if !ESCAPE_RADIUS.contains(&self.escape_radius) {
            return Err("Escape radius must be in the range 0.25–1024.".into());
        }
        let mut names = Vec::new();
        let mut seed = Parser::compile(&self.seed, &mut names)
            .map_err(|error| format!("Initial value: {error}"))?;
        // Before the first iteration these inputs are always zero. Bind them
        // here so shader constant folding, escape checks and checkpoint
        // fingerprints all see the same seed arithmetic as the CPU evaluator.
        for op in &mut seed.0 {
            if matches!(
                op,
                Instruction::Value | Instruction::Previous | Instruction::Iteration
            ) {
                *op = Instruction::Constant(Complex64::ZERO);
            }
        }
        let recurrence = Parser::compile(&self.recurrence, &mut names)
            .map_err(|error| format!("Next value: {error}"))?;

        let parameters = names
            .into_iter()
            .map(|name| {
                let Some(found) = self
                    .parameters
                    .iter()
                    .find(|parameter| parameter.name == name)
                else {
                    return Ok(Parameter::new(name, 0.0));
                };
                if !(-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&found.min)
                    || !(-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&found.max)
                    || found.min >= found.max
                    || !(found.min..=found.max).contains(&found.value)
                {
                    return Err(format!("Invalid range or value for {name}."));
                }
                Ok(found.clone())
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.parameters = parameters;
        Ok(Arc::new(Program {
            seed,
            recurrence,
            parameter_names: self
                .parameters
                .iter()
                .map(|parameter| parameter.name.clone())
                .collect(),
            shader: OnceLock::new(),
        }))
    }

    /// Creates a render snapshot from the program compiled for these settings.
    pub fn snapshot(&self, program: &Arc<Program>) -> Formula {
        let mut values = [0.0; MAX_PARAMETERS];
        for (value, parameter) in values.iter_mut().zip(&self.parameters) {
            *value = parameter.value;
        }
        Formula {
            program: Arc::clone(program),
            escape_squared: self.escape_radius * self.escape_radius,
            values,
        }
    }
}

pub struct Example {
    pub name: &'static str,
    pub explanation: &'static str,
    seed: &'static str,
    recurrence: &'static str,
    defaults: &'static [(&'static str, f64, f64, f64)],
}

impl Example {
    pub fn settings(&self) -> FormulaSettings {
        FormulaSettings {
            seed: self.seed.into(),
            recurrence: self.recurrence.into(),
            escape_radius: 4.0,
            parameters: self
                .defaults
                .iter()
                .map(|&(name, value, min, max)| Parameter {
                    name: name.into(),
                    value,
                    min,
                    max,
                })
                .collect(),
        }
    }
}

pub const QUADRATIC: Example = Example {
    name: "Quadratic",
    explanation: "Square the current value and add the pixel coordinate. At scale 1 this is the classic Mandelbrot rule.",
    seed: "0",
    recurrence: "z^2 + scale*c",
    defaults: &[("scale", 1.0, -2.0, 2.0)],
};

pub const JULIA: Example = Example {
    name: "Julia",
    explanation: "Start at each pixel and add the same complex constant after every square. Moving a and b changes that constant.",
    seed: "c",
    recurrence: "z^2 + complex(a, b)",
    defaults: &[("a", -0.123, -2.0, 2.0), ("b", 0.745, -2.0, 2.0)],
};

pub const EXAMPLES: [Example; 7] = [
    QUADRATIC,
    JULIA,
    Example {
        name: "Multibrot",
        explanation: "Replace the square with a higher power. Changing power changes the symmetry and branching.",
        seed: "0",
        recurrence: "z^power + c",
        defaults: &[("power", 3.0, 1.0, 8.0)],
    },
    Example {
        name: "Burning Ship",
        explanation: "Fold the real and imaginary parts across their axes before squaring.",
        seed: "0",
        recurrence: "absxy(z)^2 + c",
        defaults: &[],
    },
    Example {
        name: "Tricorn",
        explanation: "Mirror the imaginary part before squaring to get the three-armed outline.",
        seed: "0",
        recurrence: "conj(z)^2 + c",
        defaults: &[],
    },
    Example {
        name: "Phoenix Julia",
        explanation: "Mix part of the previous step into the next one so the orbit remembers where it was.",
        seed: "c",
        recurrence: "z^2 + a + b*prev",
        defaults: &[("a", 0.5667, -2.0, 2.0), ("b", -0.5, -2.0, 2.0)],
    },
    Example {
        name: "Real fold",
        explanation: "Square z, then fold just the real part before adding c. The imaginary part keeps its sign.",
        seed: "0",
        recurrence: "complex(abs(re(z^2)), im(z^2)) + c",
        defaults: &[],
    },
];

pub struct Program {
    seed: Expression,
    recurrence: Expression,
    parameter_names: Vec<String>,
    shader: OnceLock<Result<Shader, &'static str>>,
}

// Each expression has at most 64 leaves. Pack two complex values per WGSL vec4.
pub type Uniforms = [[f32; 4]; MAX_OPERATIONS / 2];

struct Shader {
    source: String,
    uniforms: Vec<Expression>,
}

#[derive(Clone)]
pub struct Formula {
    program: Arc<Program>,
    escape_squared: f64,
    values: [f64; MAX_PARAMETERS],
}

impl Formula {
    pub fn spatially_constant(&self) -> bool {
        !self
            .program
            .seed
            .0
            .iter()
            .chain(&self.program.recurrence.0)
            .any(|i| matches!(i, Instruction::Pixel))
    }
    // Track pixel-dependent expressions and the scale of a one-sample
    // displacement through the postfix tree. Evaluate constant subtrees with
    // the current frame's parameters before testing an additive offset.
    pub fn loses_offset(&self, spacing: f64, epsilon: f64, iterations: u32) -> bool {
        self.offset_check(spacing, epsilon, iterations, 0.)
    }
    pub fn loses_offset_at(
        &self,
        view: &crate::fractal::View,
        spacing: f64,
        epsilon: f64,
        iterations: u32,
    ) -> bool {
        let extent = view.re.to_f64().hypot(view.im.to_f64());
        self.offset_check(spacing, epsilon, iterations, extent)
    }
    fn offset_check(&self, spacing: f64, epsilon: f64, iterations: u32, extent: f64) -> bool {
        #[derive(Clone, Copy)]
        enum Term {
            Uniform(Complex64),
            Spatial(f64),
        }
        use Term::*;
        let uniform = self.spatially_constant();
        // A constant image still has a dynamic recurrence. Use the seed's
        // magnitude as the initial increment when probing single precision.
        let spacing = if uniform {
            let seed = self
                .program
                .seed
                .evaluate(
                    &Inputs {
                        c: Complex64::ZERO,
                        z: Complex64::ZERO,
                        previous: Complex64::ZERO,
                        iteration: 0,
                        parameters: &self.values,
                    },
                    &mut Scratch::default(),
                )
                .norm();
            if seed == 0. { 1. } else { seed }
        } else {
            spacing
        };
        for (is_seed, expression) in [
            (true, &self.program.seed),
            (false, &self.program.recurrence),
        ] {
            let n = if expression
                .0
                .iter()
                .any(|op| matches!(op, Instruction::Iteration))
            {
                iterations
            } else {
                0
            };
            for iteration in [0, n / 2, n].into_iter().take(if n == 0 { 1 } else { 3 }) {
                let mut stack = Vec::with_capacity(expression.0.len());
                for &op in &expression.0 {
                    let term = match op {
                        Instruction::Pixel | Instruction::Value | Instruction::Previous => {
                            Spatial(spacing)
                        }
                        Instruction::Iteration => Uniform((iteration as f64).into()),
                        Instruction::Constant(v) => Uniform(v),
                        Instruction::Parameter(i) => Uniform(self.values[i].into()),
                        Instruction::Unary(f) => match stack.pop().unwrap() {
                            Uniform(x) => Uniform(f.apply(x)),
                            Spatial(d) => Spatial(match f {
                                // Near zero the linear displacement estimate can
                                // badly overstate the variation after a power.
                                Unary::IntegerPower(n)
                                    if n > 1
                                        && d < 1.
                                        && !uniform
                                        && extent <= spacing
                                        && (is_seed
                                            || !expression.0.iter().any(|op| {
                                                matches!(
                                                    op,
                                                    Instruction::Value | Instruction::Previous
                                                )
                                            }))
                                        && n <= 3 =>
                                {
                                    d.powi(n).max(f64::MIN_POSITIVE)
                                }
                                Unary::Log if uniform => 1.,
                                _ => d,
                            }),
                        },
                        Instruction::Binary(f) => {
                            let b = stack.pop().unwrap();
                            let a = stack.pop().unwrap();
                            match (a, b) {
                                (Uniform(x), Uniform(y)) => Uniform(f.apply(x, y)),
                                (Spatial(d), Uniform(x)) | (Uniform(x), Spatial(d)) => {
                                    let scale = x.norm();
                                    if matches!(f, Binary::Add | Binary::Subtract)
                                        && d > 0.
                                        && 2. * epsilon * scale > d
                                    {
                                        return true;
                                    }
                                    Spatial(match f {
                                        Binary::Multiply => d * scale,
                                        Binary::Divide if matches!(a, Spatial(_)) => d / scale,
                                        _ => d,
                                    })
                                }
                                (Spatial(d), Spatial(e)) => Spatial(d.min(e)),
                            }
                        }
                    };
                    stack.push(term);
                }
            }
        }
        false
    }
    pub fn gpu_program(&self) -> Result<(&str, Uniforms, f32, usize), &'static str> {
        let shader = self
            .program
            .shader
            .get_or_init(|| {
                let mut uniforms = Vec::new();
                let seed = self
                    .program
                    .seed
                    .shader_function("initial", &mut uniforms)?;
                let rule = self
                    .program
                    .recurrence
                    .shader_function("next_value", &mut uniforms)?;
                Ok(Shader {
                    source: format!("const NATIVE: bool = false;\n{seed}\n{rule}"),
                    uniforms,
                })
            })
            .as_ref()
            .map_err(|error| *error)?;
        let mut params = [[0.0; 4]; MAX_OPERATIONS / 2];
        let inputs = Inputs {
            c: Complex64::ZERO,
            z: Complex64::ZERO,
            previous: Complex64::ZERO,
            iteration: 0,
            parameters: &self.values,
        };
        let mut scratch = Scratch::default();
        for (i, expression) in shader.uniforms.iter().enumerate() {
            let value = expression.evaluate(&inputs, &mut scratch);
            if needs_double(value.re) || needs_double(value.im) {
                return Err("formula parameter expression needs double precision");
            }
            let offset = 2 * (i % 2);
            params[i / 2][offset] = value.re as f32;
            params[i / 2][offset + 1] = value.im as f32;
        }
        // Round both the radius and the seed in the same domain before squaring.
        let radius = self.escape_squared.sqrt() as f32;
        let radius_squared = radius * radius;
        for expression in [&self.program.seed, &self.program.recurrence] {
            if expression.0.iter().any(|op| {
                matches!(
                    op,
                    Instruction::Pixel
                        | Instruction::Value
                        | Instruction::Previous
                        | Instruction::Iteration
                )
            }) {
                continue;
            }
            let z = expression.evaluate(&inputs, &mut scratch);
            let r = z.re as f32;
            let i = z.im as f32;
            let squared = r * r + i * i;
            if (z.norm_sqr() <= self.escape_squared) != (squared <= radius_squared)
                || ((r != 0.0 && i != 0.0)
                    && (squared - radius_squared).abs() <= 4.0 * f32::EPSILON * radius_squared)
            {
                return Err("constant escape threshold needs double precision");
            }
        }
        Ok((
            &shader.source,
            params,
            radius_squared,
            self.program.recurrence.0.len(),
        ))
    }

    // Adapt c ± a constant (including time-evaluated parameters) to take the
    // small pixel offset as input. Subtract the centre in fixed point first.
    pub fn relative_to(&self, view: &crate::fractal::View, spacing: f64) -> Option<Self> {
        use crate::fixed::Fixed;
        use Instruction::{Constant, Parameter, Pixel};
        let translate = |expression: &Expression| {
            let bound = Expression(
                expression
                    .0
                    .iter()
                    .map(|op| match *op {
                        Parameter(i) => Constant(self.values[i].into()),
                        other => other,
                    })
                    .collect(),
                expression.1.clone(),
            );
            let mut precise = Vec::new();
            let instructions = bound.fold(Some(&mut precise));
            let mut code = Vec::with_capacity(instructions.len());
            let mut index = 0;
            while index < instructions.len() {
                let op = instructions[index];
                index += 1;
                code.push(op);
                if !matches!(op, Pixel) {
                    continue;
                }
                // Fold the entire consecutive c +/- constant chain before rounding.
                let (mut x, mut y) = (view.re.clone(), view.im.clone());
                let start = index;
                while let Some(&Constant(offset)) = instructions.get(index) {
                    let sign = match instructions.get(index + 1) {
                        Some(Instruction::Binary(Binary::Subtract)) => -1,
                        Some(Instruction::Binary(Binary::Add)) => 1,
                        _ => break,
                    };
                    if !offset.is_finite() {
                        return None;
                    }
                    let (mut dx, mut dy) = precise[index].clone().unwrap_or_else(|| {
                        (Fixed::from_f64(offset.re), Fixed::from_f64(offset.im))
                    });
                    if sign < 0 {
                        dx.0 = -dx.0;
                        dy.0 = -dy.0;
                    }
                    x = x.add(&dx);
                    y = y.add(&dy);
                    index += 2;
                }
                let (x, y) = (x.to_f64(), y.to_f64());
                if index == start || x.abs().max(y.abs()) * 2. * f64::EPSILON > spacing {
                    return None;
                }
                code.push(Constant(Complex64::new(x, y)));
                code.push(Instruction::Binary(Binary::Add));
            }
            Some(Expression(code, Default::default()))
        };
        Some(Self {
            program: Arc::new(Program {
                seed: translate(&self.program.seed)?,
                recurrence: translate(&self.program.recurrence)?,
                parameter_names: self.program.parameter_names.clone(),
                shader: OnceLock::new(),
            }),
            ..self.clone()
        })
    }

    pub fn evaluated_parameters(&self) -> impl Iterator<Item = (&str, f64)> {
        self.program
            .parameter_names
            .iter()
            .zip(self.values)
            .map(|(name, value)| (name.as_str(), value))
    }

    pub fn fingerprint(&self) -> String {
        format!(
            "{:?}|{:?}|{:?}|{:?}|{}",
            (
                &self.program.seed.0,
                self.program
                    .seed
                    .0
                    .iter()
                    .any(|i| matches!(i, Instruction::Pixel))
                    .then_some(&self.program.seed.1)
            ),
            (&self.program.recurrence.0, &self.program.recurrence.1),
            self.program.parameter_names,
            self.values,
            self.escape_squared,
        )
    }

    pub fn parameter_index(&self, name: &str) -> Option<usize> {
        self.program
            .parameter_names
            .iter()
            .position(|parameter| parameter == name)
    }

    #[cfg(test)]
    pub fn parameter(&self, index: usize) -> Option<f64> {
        (index < self.program.parameter_names.len()).then(|| self.values[index])
    }

    pub fn set_parameter(&mut self, index: usize, value: f64) {
        self.values[index] = value;
    }

    pub fn escape(
        &self,
        c: Complex64,
        max_iterations: u32,
        generation: u64,
        current: &AtomicU64,
        scratch: &mut Scratch,
    ) -> f32 {
        let mut inputs = Inputs {
            c,
            z: Complex64::ZERO,
            previous: Complex64::ZERO,
            iteration: 0,
            parameters: &self.values,
        };
        inputs.z = self.program.seed.evaluate(&inputs, scratch);
        let mut last_squared = inputs.z.norm_sqr();
        if !last_squared.is_finite() || last_squared > self.escape_squared {
            return 0.0;
        }
        for step in 0..max_iterations {
            if step & 63 == 0 && current.load(Ordering::Relaxed) != generation {
                return -1.0;
            }
            inputs.iteration = step;
            let next = self.program.recurrence.evaluate(&inputs, scratch);
            let squared = next.norm_sqr();
            if !squared.is_finite() {
                return (step + 1) as f32;
            }
            if squared > self.escape_squared {
                // Estimate where this step crossed the bailout circle without
                // assuming the growth rate of the quadratic Mandelbrot formula.
                let fraction = (self.escape_squared - last_squared) / (squared - last_squared);
                return (step as f64 + fraction) as f32;
            }
            last_squared = squared;
            inputs.previous = inputs.z;
            inputs.z = next;
        }
        -1.0
    }
}

struct Inputs<'a> {
    c: Complex64,
    z: Complex64,
    previous: Complex64,
    iteration: u32,
    parameters: &'a [f64; MAX_PARAMETERS],
}

pub struct Scratch([Complex64; MAX_OPERATIONS]);

impl Default for Scratch {
    fn default() -> Self {
        Self([Complex64::ZERO; MAX_OPERATIONS])
    }
}

// Decimal text indexed by postfix instruction. Only the relative camera
// rewrite needs it. The per-sample evaluator still reads plain f64 constants.
struct Expression(Vec<Instruction>, std::collections::BTreeMap<usize, String>);

#[derive(Clone, Copy, Debug)]
enum Instruction {
    Constant(Complex64),
    Pixel,
    Value,
    Previous,
    Iteration,
    Parameter(usize),
    Unary(Unary),
    Binary(Binary),
}

#[derive(Clone, Copy, Debug)]
enum Unary {
    Negate,
    IntegerPower(i32),
    Abs,
    AbsComponents,
    Argument,
    Conjugate,
    Real,
    Imaginary,
    Sin,
    Cos,
    Exp,
    Log,
    LogOnePlus,
    Sqrt,
}

impl Unary {
    fn apply(self, value: Complex64) -> Complex64 {
        match self {
            Self::Negate => -value,
            Self::IntegerPower(2) => value * value,
            Self::IntegerPower(3) => value * value * value,
            Self::IntegerPower(power) => value.powi(power),
            Self::Abs => value.norm().into(),
            Self::AbsComponents => Complex64::new(value.re.abs(), value.im.abs()),
            // Match phase() in fractal.wgsl, including negated complex zero.
            Self::Argument if value == Complex64::ZERO => Complex64::ZERO,
            Self::Argument => value.arg().into(),
            Self::Conjugate => value.conj(),
            Self::Real => value.re.into(),
            Self::Imaginary => value.im.into(),
            Self::Sin => value.sin(),
            Self::Cos => value.cos(),
            Self::Exp => value.exp(),
            Self::Log => value.ln(),
            // |1+z|² = 1 + 2 Re(z) + |z|². Avoid rounding away the
            // displacement before taking the logarithm near the origin.
            Self::LogOnePlus if value.norm_sqr() < 0.25 => Complex64::new(
                0.5 * (2. * value.re + value.norm_sqr()).ln_1p(),
                value.im.atan2(1. + value.re),
            ),
            Self::LogOnePlus => (Complex64::ONE + value).ln(),
            Self::Sqrt => value.sqrt(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Power,
    Complex,
}

impl Binary {
    fn apply(self, left: Complex64, right: Complex64) -> Complex64 {
        match self {
            Self::Add => left + right,
            Self::Subtract => left - right,
            Self::Multiply => left * right,
            Self::Divide => left.fdiv(right),
            Self::Power if right.im == 0.0 => {
                if let Some(power) = small_integer(right.re) {
                    Unary::IntegerPower(power).apply(left)
                } else if left == Complex64::ZERO && right.re > 0.0 {
                    Complex64::ZERO
                } else {
                    left.powf(right.re)
                }
            }
            Self::Power => left.powc(right),
            Self::Complex => Complex64::new(left.re, right.re),
        }
    }
}

fn needs_double(x: f64) -> bool {
    let rounded = x as f32;
    !rounded.is_finite()
        || (x != 0.0 && !rounded.is_normal())
        || (x != f64::from(rounded) && rounded.fract() == 0.0)
}

fn small_integer(value: f64) -> Option<i32> {
    (value.fract() == 0.0 && (-32.0..=32.0).contains(&value)).then_some(value as i32)
}

type Anchor = (crate::fixed::Fixed, crate::fixed::Fixed);

impl Expression {
    // Keep the original decimal operands until a literal sum or difference
    // has been evaluated. This runs once, before CPU and shader code diverge.
    fn decimal_sums(self) -> Self {
        use crate::fixed::Fixed;
        let mut ops = Vec::new();
        let mut literals = std::collections::BTreeMap::<usize, String>::new();
        for (i, op) in self.0.into_iter().enumerate() {
            let n = ops.len();
            if let Some(text) = self.1.get(&i) {
                literals.insert(n, text.clone());
            }
            if let Instruction::Binary(f @ (Binary::Add | Binary::Subtract)) = op
                && n >= 2
                && let (Some(a), Some(b)) = (literals.get(&(n - 2)), literals.get(&(n - 1)))
                && let (Ok(x), Ok(y)) = (Fixed::parse(a), Fixed::parse(b))
                && (x.to_f64().abs().max(y.to_f64().abs()) >= 1e12 || a.len().max(b.len()) > 15)
            {
                let sum = if matches!(f, Binary::Add) {
                    x.add(&y)
                } else {
                    x.sub(&y)
                };
                let value = sum.to_f64();
                if value.is_finite() {
                    ops.truncate(n - 2);
                    ops.push(Instruction::Constant(value.into()));
                    literals.remove(&(n - 1));
                    literals.insert(n - 2, sum.storage_decimal());
                    continue;
                }
            }
            ops.push(op);
        }
        Self(ops, literals)
    }
    // Only remove exact inverse pairs applied directly to c. Match decimal
    // spellings as well as values: distinct anchors may round to the same f64.
    fn cancel_offsets(self) -> Self {
        use Instruction::{Binary as Op, Constant, Parameter, Pixel};
        let mut out = Vec::new();
        let mut anchors = std::collections::BTreeMap::new();
        for (i, op) in self.0.into_iter().enumerate() {
            if let Some(literal) = self.1.get(&i) {
                anchors.insert(out.len(), literal.clone());
            }
            out.push(op);
            if let [.., Pixel, a, Op(first), b, Op(second)] = out.as_slice() {
                let n = out.len();
                let same = match (a, b) {
                    (Constant(x), Constant(y)) => {
                        x == y && anchors.get(&(n - 4)) == anchors.get(&(n - 2))
                    }
                    (Parameter(x), Parameter(y)) => x == y,
                    _ => false,
                };
                if same
                    && matches!(
                        (first, second),
                        (Binary::Add, Binary::Subtract) | (Binary::Subtract, Binary::Add)
                    )
                {
                    out.truncate(n - 4);
                    anchors.remove(&(n - 4));
                    anchors.remove(&(n - 2));
                }
            }
        }
        Self(out, anchors)
    }
    // Collapse literal subexpressions in CPU precision before narrowing shader constants.
    // Keep the original instructions for project fingerprints and the CPU evaluator.
    fn shader_instructions(&self) -> Vec<Instruction> {
        self.fold(None)
    }

    fn fold(&self, mut exact: Option<&mut Vec<Option<Anchor>>>) -> Vec<Instruction> {
        use crate::fixed::Fixed;
        use Instruction::{Binary, Constant, Unary};
        let mut code = Vec::with_capacity(self.0.len());
        for (index, &op) in self.0.iter().enumerate() {
            let folded = match (op, code.as_slice()) {
                (Unary(f), [.., Constant(x)]) => Some((1, f.apply(*x))),
                (Binary(f), [.., Constant(a), Constant(b)]) => Some((2, f.apply(*a, *b))),
                _ => None,
            };
            if let Some(stack) = exact.as_deref_mut() {
                let anchor = match (op, stack.as_slice()) {
                    (Constant(_), _) => self
                        .1
                        .get(&index)
                        .and_then(|n| Fixed::parse(n).ok())
                        .map(|x| (x, Fixed::zero())),
                    (Unary(self::Unary::Negate), [.., Some((x, y))]) => {
                        Some((Fixed(-&x.0), Fixed(-&y.0)))
                    }
                    (Binary(self::Binary::Add), [.., Some((x, y)), Some((a, b))]) => {
                        Some((x.add(a), y.add(b)))
                    }
                    (Binary(self::Binary::Subtract), [.., Some((x, y)), Some((a, b))]) => {
                        Some((x.sub(a), y.sub(b)))
                    }
                    (Binary(self::Binary::Complex), [.., Some((x, _)), Some((y, _))]) => {
                        Some((x.clone(), y.clone()))
                    }
                    _ => None,
                };
                if let Some((count, _)) = folded {
                    stack.truncate(stack.len() - count);
                }
                stack.push(anchor);
            }
            if let Some((count, value)) = folded {
                code.truncate(code.len() - count);
                code.push(Constant(value));
            } else {
                code.push(op);
            }
        }
        code
    }

    // For each postfix subtree, remember where it starts if it depends only on
    // parameters and literals. Evaluate maximal such subtrees once per frame in
    // f64. Changing a slider updates the uniforms without recompiling the shader.
    fn extract_uniforms(&self, uniforms: &mut Vec<Expression>) -> Vec<Instruction> {
        use Instruction::{Binary, Constant, Parameter, Unary};
        let code = self.shader_instructions();
        let mut starts: Vec<Option<usize>> = Vec::with_capacity(code.len());
        let mut stack = Vec::new();
        for (i, op) in code.iter().enumerate() {
            let start = match op {
                Constant(_) | Parameter(_) => Some(i),
                Unary(_) => stack.pop().unwrap(),
                Binary(_) => {
                    let right = stack.pop().unwrap();
                    let left = stack.pop().unwrap();
                    right.and(left)
                }
                _ => None,
            };
            stack.push(start);
            starts.push(start);
        }
        let mut output = Vec::new();
        let mut end = code.len();
        while end > 0 {
            let last = end - 1;
            if let Some(start) = starts[last]
                && !matches!(code[last], Constant(_))
            {
                output.push(Parameter(uniforms.len()));
                uniforms.push(Expression(code[start..end].to_vec(), Default::default()));
                end = start;
            } else {
                output.push(code[last]);
                end = last;
            }
        }
        output.reverse();
        output
    }

    fn shader_function(
        &self,
        name: &str,
        uniforms: &mut Vec<Expression>,
    ) -> Result<String, &'static str> {
        use std::fmt::Write;

        let mut source = format!(
            "fn {name}(c: vec2<f32>, z: vec2<f32>, previous: vec2<f32>, iteration: u32) -> vec2<f32> {{\n"
        );
        let mut stack = Vec::new();
        for (index, instruction) in self.extract_uniforms(uniforms).iter().enumerate() {
            let expression = match *instruction {
                Instruction::Constant(value) => {
                    let (real, imaginary) = (value.re as f32, value.im as f32);
                    if needs_double(value.re) || needs_double(value.im) {
                        return Err("formula constant needs double precision");
                    }
                    format!(
                        "vec2<f32>(bitcast<f32>({}u), bitcast<f32>({}u))",
                        real.to_bits(),
                        imaginary.to_bits()
                    )
                }
                Instruction::Pixel => "c".into(),
                Instruction::Value => "z".into(),
                Instruction::Previous => "previous".into(),
                Instruction::Iteration => "vec2<f32>(f32(iteration), 0.0)".into(),
                Instruction::Parameter(parameter) => {
                    let components = if parameter % 2 == 0 { "xy" } else { "zw" };
                    format!("cfg.params[{}u].{components}", parameter / 2)
                }
                Instruction::Unary(op) => {
                    let value = stack.pop().expect("compiled expression has an operand");
                    match op {
                        Unary::Negate => format!("-v{value}"),
                        Unary::IntegerPower(2) => format!("cmul(v{value}, v{value})"),
                        Unary::IntegerPower(3) => {
                            format!("cmul(cmul(v{value}, v{value}), v{value})")
                        }
                        Unary::IntegerPower(power) => format!("cipow(v{value}, {power}i)"),
                        Unary::Abs => format!("vec2<f32>(magnitude(v{value}), 0.0)"),
                        Unary::AbsComponents => format!("abs(v{value})"),
                        Unary::Argument => format!("vec2<f32>(phase(v{value}), 0.0)"),
                        Unary::Conjugate => format!("v{value} * vec2<f32>(1.0, -1.0)"),
                        Unary::Real => format!("vec2<f32>(v{value}.x, 0.0)"),
                        Unary::Imaginary => format!("vec2<f32>(v{value}.y, 0.0)"),
                        Unary::Sin => format!("csin(v{value})"),
                        Unary::Cos => format!("ccos(v{value})"),
                        Unary::Exp => format!("cexp(v{value})"),
                        Unary::LogOnePlus => return Err("log(1+x) needs stable double precision"),
                        Unary::Log => format!("clog(v{value})"),
                        Unary::Sqrt => format!("cpow(v{value}, vec2<f32>(0.5, 0.0))"),
                    }
                }
                Instruction::Binary(op) => {
                    let right = stack
                        .pop()
                        .expect("compiled expression has a right operand");
                    let left = stack.pop().expect("compiled expression has a left operand");
                    match op {
                        Binary::Add => format!("v{left} + v{right}"),
                        Binary::Subtract => format!("v{left} - v{right}"),
                        Binary::Multiply => format!("cmul(v{left}, v{right})"),
                        Binary::Divide => format!("cdiv(v{left}, v{right})"),
                        Binary::Power => format!("cpow(v{left}, v{right})"),
                        Binary::Complex => format!("vec2<f32>(v{left}.x, v{right}.x)"),
                    }
                }
            };
            writeln!(source, "let v{index} = {expression};").unwrap();
            stack.push(index);
        }
        writeln!(source, "return v{};\n}}", stack[0]).unwrap();
        Ok(source)
    }

    fn evaluate(&self, inputs: &Inputs<'_>, scratch: &mut Scratch) -> Complex64 {
        let stack = &mut scratch.0;
        let mut len = 0;
        for instruction in &self.0 {
            let value = match *instruction {
                Instruction::Constant(value) => value,
                Instruction::Pixel => inputs.c,
                Instruction::Value => inputs.z,
                Instruction::Previous => inputs.previous,
                Instruction::Iteration => (inputs.iteration as f64).into(),
                Instruction::Parameter(index) => inputs.parameters[index].into(),
                Instruction::Unary(op) => {
                    len -= 1;
                    op.apply(stack[len])
                }
                Instruction::Binary(op) => {
                    len -= 2;
                    op.apply(stack[len], stack[len + 1])
                }
            };
            stack[len] = value;
            len += 1;
        }
        stack[0]
    }
}

struct Parser<'a, 'b> {
    source: &'a str,
    pos: usize,
    instructions: Vec<Instruction>,
    decimals: std::collections::BTreeMap<usize, String>,
    names: &'b mut Vec<String>,
}

impl<'a, 'b> Parser<'a, 'b> {
    fn compile(source: &'a str, names: &'b mut Vec<String>) -> Result<Expression, String> {
        if !source.is_ascii() {
            return Err("Use ASCII in the expression, for example * for multiplication.".into());
        }
        if source.len() > MAX_EXPRESSION_BYTES {
            return Err(format!("Use at most {MAX_EXPRESSION_BYTES} characters."));
        }
        let mut parser = Self {
            source,
            pos: 0,
            instructions: Vec::new(),
            decimals: Default::default(),
            names,
        };
        parser.expression(0, 0)?;
        if parser.peek().is_some() {
            return Err(parser.error("Unexpected input. Use * for multiplication."));
        }
        Ok(Expression(parser.instructions, parser.decimals)
            .decimal_sums()
            .cancel_offsets())
    }

    fn peek(&mut self) -> Option<u8> {
        while self.byte().is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.pos += 1;
        }
        self.byte()
    }

    fn byte(&self) -> Option<u8> {
        self.source.as_bytes().get(self.pos).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error(&format!("Expected '{}'.", char::from(byte))))
        }
    }

    fn error(&self, message: &str) -> String {
        let before = &self.source[..self.pos];
        let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").len() + 1;
        format!("line {line}, column {column}. {message}")
    }

    fn emit(&mut self, instruction: Instruction) -> Result<(), String> {
        if self.instructions.len() == MAX_OPERATIONS {
            return Err(self.error("Expression is too complex."));
        }
        self.instructions.push(instruction);
        Ok(())
    }

    fn expression(&mut self, min_binding: u8, depth: usize) -> Result<(), String> {
        if depth >= MAX_DEPTH {
            return Err(self.error("Expression is nested too deeply."));
        }
        match self.peek() {
            Some(b'+' | b'-') => {
                let negate = self.byte() == Some(b'-');
                self.pos += 1;
                self.expression(5, depth + 1)?;
                if negate {
                    self.emit(Instruction::Unary(Unary::Negate))?;
                }
            }
            Some(b'(') => {
                self.pos += 1;
                self.expression(0, depth + 1)?;
                self.expect(b')')?;
            }
            Some(b'0'..=b'9' | b'.') => self.number()?,
            Some(byte) if byte.is_ascii_alphabetic() || byte == b'_' => {
                self.identifier(depth)?;
            }
            _ => return Err(self.error("Expected a number, variable, function or parenthesis.")),
        }
        while let Some((left, right, op)) = match self.peek() {
            Some(b'+') => Some((1, 2, Binary::Add)),
            Some(b'-') => Some((1, 2, Binary::Subtract)),
            Some(b'*') => Some((3, 4, Binary::Multiply)),
            Some(b'/') => Some((3, 4, Binary::Divide)),
            Some(b'^') => Some((7, 7, Binary::Power)),
            _ => None,
        } {
            if left < min_binding {
                break;
            }
            self.pos += 1;
            let rhs_start = self.instructions.len();
            self.expression(right, depth + 1)?;
            if let Binary::Power = op {
                let exponent = match &self.instructions[rhs_start..] {
                    [Instruction::Constant(value)] if value.im == 0.0 => small_integer(value.re),
                    [
                        Instruction::Constant(value),
                        Instruction::Unary(Unary::Negate),
                    ] if value.im == 0.0 => small_integer(-value.re),
                    _ => None,
                };
                if let Some(exponent) = exponent {
                    self.instructions.truncate(rhs_start);
                    self.decimals.retain(|index, _| *index < rhs_start);
                    self.emit(Instruction::Unary(Unary::IntegerPower(exponent)))?;
                    continue;
                }
            }
            self.emit(Instruction::Binary(op))?;
        }
        Ok(())
    }

    fn digits(&mut self) {
        while self.byte().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    fn number(&mut self) -> Result<(), String> {
        let start = self.pos;
        self.digits();
        if self.byte() == Some(b'.') {
            self.pos += 1;
            self.digits();
        }
        if matches!(self.byte(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.byte(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            self.digits();
        }
        let value = self.source[start..self.pos]
            .parse::<f64>()
            .map_err(|_| self.error("Invalid number."))?;
        if !value.is_finite() {
            return Err(self.error("Number is outside the supported range."));
        }
        self.decimals
            .insert(self.instructions.len(), self.source[start..self.pos].into());
        self.emit(Instruction::Constant(value.into()))
    }

    fn identifier(&mut self, depth: usize) -> Result<(), String> {
        let start = self.pos;
        while self
            .byte()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            self.pos += 1;
        }
        let name = &self.source[start..self.pos];
        if self.peek() == Some(b'(') {
            return self.function(name, depth + 1);
        }
        let instruction = match name {
            "c" => Instruction::Pixel,
            "z" => Instruction::Value,
            "prev" => Instruction::Previous,
            "n" => Instruction::Iteration,
            "i" => Instruction::Constant(Complex64::I),
            "pi" => Instruction::Constant(std::f64::consts::PI.into()),
            "e" => Instruction::Constant(std::f64::consts::E.into()),
            _ => {
                if name.len() > 24 {
                    return Err(self.error("Use at most 24 characters in a parameter name."));
                }
                let index = match self.names.iter().position(|existing| existing == name) {
                    Some(index) => index,
                    None if self.names.len() < MAX_PARAMETERS => {
                        self.names.push(name.into());
                        self.names.len() - 1
                    }
                    None => return Err(self.error("Use at most eight parameters.")),
                };
                Instruction::Parameter(index)
            }
        };
        self.emit(instruction)
    }

    fn function(&mut self, name: &str, depth: usize) -> Result<(), String> {
        let unary = match name {
            "abs" => Some(Unary::Abs),
            "absxy" => Some(Unary::AbsComponents),
            "arg" => Some(Unary::Argument),
            "conj" => Some(Unary::Conjugate),
            "re" => Some(Unary::Real),
            "im" => Some(Unary::Imaginary),
            "sin" => Some(Unary::Sin),
            "cos" => Some(Unary::Cos),
            "exp" => Some(Unary::Exp),
            "log" | "ln" => Some(Unary::Log),
            "sqrt" => Some(Unary::Sqrt),
            "complex" => None,
            _ => return Err(self.error(&format!("Unknown function '{name}'."))),
        };
        self.pos += 1; // Opening parenthesis.
        let start = self.instructions.len();
        self.expression(0, depth)?;
        if unary.is_none() {
            self.expect(b',')?;
            self.expression(0, depth)?;
        }
        self.expect(b')')?;
        // log((k+x)/k) needs the same log1p path as log(1+x/k).
        // Only rewrite identical short literal operands of the outer sum.
        let end = self.instructions.len();
        if matches!(unary, Some(Unary::Log))
            && end >= start + 5
            && matches!(
                self.instructions[end - 1],
                Instruction::Binary(Binary::Divide)
            )
            && matches!(self.instructions[end - 3], Instruction::Binary(Binary::Add))
            && let Instruction::Constant(k) = self.instructions[end - 2]
            && k.re > 0.
            && k.im == 0.
            && self.decimals.get(&(end - 2)).is_some_and(|v| v.len() <= 15)
        {
            let mut depth = 1;
            let mut right = end - 4;
            for i in (start..=end - 4).rev() {
                match self.instructions[i] {
                    Instruction::Binary(_) => depth += 1,
                    Instruction::Unary(_) => {}
                    _ => depth -= 1,
                }
                if depth == 0 {
                    right = i;
                    break;
                }
            }
            let same = |i: usize| {
                matches!(self.instructions[i],Instruction::Constant(v) if v==k)
                    && self.decimals.get(&i) == self.decimals.get(&(end - 2))
            };
            let index = if right == start + 1 && same(start) {
                Some(start)
            } else if right == end - 4 && same(right) {
                Some(right)
            } else {
                None
            };
            if let Some(index) = index {
                self.instructions.remove(end - 3);
                self.instructions.remove(index);
                self.decimals.remove(&index);
                let tail = self.decimals.split_off(&index);
                self.decimals.extend(
                    tail.into_iter()
                        .map(|(i, s)| (i - 1 - usize::from(i > end - 3), s)),
                );
                return self.emit(Instruction::Unary(Unary::LogOnePlus));
            }
        }
        // Recognise either order of the outer sum only. A leading 1
        // in (1+x)+y is not itself an operand of that outer addition.
        if matches!(unary, Some(Unary::Log))
            && matches!(
                self.instructions.last(),
                Some(Instruction::Binary(Binary::Add))
            )
        {
            let last = self.instructions.len() - 2;
            let mut pending = 1;
            let mut right = last;
            for index in (start..=last).rev() {
                match self.instructions[index] {
                    Instruction::Binary(_) => pending += 1,
                    Instruction::Unary(_) => {}
                    _ => pending -= 1,
                }
                if pending == 0 {
                    right = index;
                    break;
                }
            }
            let one = |i: usize| {
                matches!(self.instructions[i],Instruction::Constant(v) if v==Complex64::ONE)
                    && self.decimals.get(&i).is_some_and(|s| s.len() <= 15)
            };
            let remove = if right == start + 1 && one(start) {
                Some(start)
            } else if right == last && one(last) {
                Some(last)
            } else {
                None
            };
            if let Some(index) = remove {
                self.instructions.pop();
                self.instructions.remove(index);
                self.decimals.remove(&index);
                let tail = self.decimals.split_off(&index);
                self.decimals
                    .extend(tail.into_iter().map(|(i, s)| (i - 1, s)));
                return self.emit(Instruction::Unary(Unary::LogOnePlus));
            }
        }
        self.emit(unary.map_or(Instruction::Binary(Binary::Complex), Instruction::Unary))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_signed_zero_has_zero_argument() {
        for x in [0., -0.] {
            for y in [0., -0.] {
                let angle = Unary::Argument.apply(Complex64::new(x, y));
                assert_eq!(angle.re.to_bits(), 0);
                assert_eq!(angle.im.to_bits(), 0);
            }
        }
        assert_eq!(
            Unary::Argument.apply(Complex64::new(-1., 0.)).re,
            std::f64::consts::PI
        );
    }

    #[test]
    #[ignore = "requires hardware compute"]
    fn signed_zero_escape_matches_on_cpu_and_gpu() {
        use crate::fractal::{self, RenderRequest, View};
        let generation = AtomicU64::new(1);
        for recurrence in ["arg(z)", "arg(-z)", "arg(conj(z))", "arg(-conj(z))"] {
            let mut settings = QUADRATIC.settings();
            settings.seed = "0".into();
            settings.recurrence = recurrence.into();
            settings.escape_radius = 1.;
            let program = settings.compile().unwrap();
            let request = RenderRequest {
                camera_aspect: None,
                generation: 1,
                view: View::default(),
                formula: Some(settings.snapshot(&program)),
                width: 8,
                height: 8,
                max_iterations: 32,
                samples: 1,
            };
            let cpu = fractal::render(&request, &generation, false).unwrap();
            let gpu = crate::gpu::render(&request, &generation, false)
                .unwrap()
                .unwrap();
            assert!(cpu.values.iter().all(|x| *x < 0.), "{recurrence}");
            assert_eq!(cpu.values, gpu.values, "{recurrence}");
        }
    }

    #[test]
    fn mirrored_centre_pixels_on_the_escape_radius_have_the_same_classification() {
        use crate::fixed::Fixed;
        use crate::fractal::{self, RenderRequest, View};
        let mut settings = JULIA.settings();
        settings.seed = "c".into();
        settings.recurrence = "z".into();
        settings.escape_radius = 0.3;
        let program = settings.compile().unwrap();
        for x in ["0.3", "-0.3"] {
            let request = RenderRequest {
                camera_aspect: None,
                generation: 1,
                view: View {
                    re: Fixed::parse(x).unwrap(),
                    ..View::default()
                },
                formula: Some(settings.snapshot(&program)),
                width: 3,
                height: 3,
                max_iterations: 32,
                samples: 1,
            };
            let frame = fractal::render(&request, &AtomicU64::new(1), false).unwrap();
            assert_eq!(frame.values[4], -1., "{x}");
        }
    }

    fn computed_seed(seed: &str) -> Formula {
        let mut settings = JULIA.settings();
        settings.seed = seed.into();
        settings.recurrence = "z^2+c".into();
        settings.escape_radius = 0.4;
        let program = settings.compile().unwrap();
        settings.snapshot(&program)
    }

    #[test]
    fn seed_uses_the_known_starting_state_before_gpu_rounding() {
        let literal = computed_seed("0.4");
        let folded = computed_seed("0 + 0.6 - 0.2");
        for initial in ["z", "prev", "n"] {
            let formula = computed_seed(&format!("{initial} + 0.6 - 0.2"));
            assert_eq!(formula.fingerprint(), folded.fingerprint());
            assert_eq!(
                formula.gpu_program().unwrap().0,
                literal.gpu_program().unwrap().0
            );
            assert!(formula.gpu_program().unwrap().0.contains("cmul("));
        }
    }

    #[test]
    #[ignore = "requires a hardware compute adapter"]
    fn computed_initial_value_preserves_gpu_escape_classification() {
        use crate::fractal::{self, RenderRequest, View};
        let generation = AtomicU64::new(1);
        let request = RenderRequest {
            camera_aspect: None,
            generation: 1,
            view: View::default(),
            formula: Some(computed_seed("z + 0.6 - 0.2")),
            width: 128,
            height: 96,
            max_iterations: 64,
            samples: 1,
        };
        let cpu = fractal::render(&request, &generation, false).unwrap();
        let gpu = crate::gpu::render(&request, &generation, false)
            .unwrap()
            .unwrap();
        let interior = |values: &[f32]| values.iter().filter(|&&x| x < 0.).count();
        let expected = interior(&cpu.values);
        let actual = interior(&gpu.values);
        eprintln!(
            "Computed seed, {expected} CPU interior pixels and {actual} on {}",
            gpu.renderer
        );
        assert!(expected > 100);
        assert!(actual.abs_diff(expected) < 8);
    }

    #[test]
    fn constant_arithmetic_precedes_shader_rounding() {
        let mut settings = JULIA.settings();
        settings.recurrence = "z^2+c+(1.00000001-1)*1e8".into();
        let program = settings.compile().unwrap();
        let code = program.recurrence.shader_instructions();
        assert!(matches!(code[4], Instruction::Constant(x) if (x.re - 1.0).abs() < 1e-7));
        assert!(settings.snapshot(&program).gpu_program().is_err());
    }

    #[test]
    fn gpu_keeps_parameter_arithmetic_in_double_precision_until_upload() {
        let mut settings = JULIA.settings();
        settings.seed = "complex(a,b)".into();
        settings.recurrence = "z^2+c+(a-0.50000001)*1e8".into();
        settings.parameters[0].value = 0.5;
        let program = settings.compile().unwrap();
        let mut formula = settings.snapshot(&program);
        // This result rounds to an integer. Route to CPU instead of losing detail.
        assert!(formula.gpu_program().is_err());
        formula.set_parameter(0, 0.5000000125);
        let (source, values, _, _) = formula.gpu_program().unwrap();
        assert!(source.contains("cfg.params[0u].zw"));
        assert_eq!(values[0][0], 0.5);
        assert!((values[0][2] - 0.25).abs() < 1e-6);
        let cached = source.to_owned();
        formula.set_parameter(0, 0.500000015);
        let (source, next, _, _) = formula.gpu_program().unwrap();
        assert_eq!(source, cached);
        assert!((next[0][2] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn powers_bind_correctly_to_negatives_and_complex_exponents() {
        let expression =
            Parser::compile("complex(-2^2 + 2^3^2, 2^-2) + c^i", &mut Vec::new()).unwrap();
        let inputs = Inputs {
            c: Complex64::new(-1.0, 0.0),
            z: Complex64::ZERO,
            previous: Complex64::ZERO,
            iteration: 0,
            parameters: &[0.0; MAX_PARAMETERS],
        };
        let value = expression.evaluate(&inputs, &mut Scratch::default());
        assert!((value.re - (508.0 + (-std::f64::consts::PI).exp())).abs() < 1e-12);
        assert!((value.im - 0.25).abs() < 1e-12);
    }

    #[test]
    fn edited_expressions_keep_parameter_settings_by_name() {
        let mut settings = JULIA.settings();
        settings.compile().unwrap();
        settings.parameters[0].value = -0.74;
        settings.parameters[0].min = -0.8;
        settings.seed = "complex(b, shift) + c".into();
        settings.recurrence = "z^2 + a + b*prev".into();
        let program = settings.compile().unwrap();
        let names: Vec<_> = settings
            .parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, ["b", "shift", "a"]);
        assert_eq!(settings.parameters[2].min, -0.8);
        let formula = settings.snapshot(&program);
        assert_eq!(formula.parameter(2), Some(-0.74));
        assert_eq!(formula.parameter(3), None);
    }

    #[test]
    fn expression_limits_distinguish_unicode_from_excess_ascii() {
        let mut settings = JULIA.settings();
        settings.recurrence = "×".repeat(MAX_EXPRESSION_BYTES / 2 + 1);
        assert!(settings.compile().err().unwrap().contains("Use ASCII"));
        settings.recurrence = "z".repeat(MAX_EXPRESSION_BYTES + 1);
        assert!(settings.compile().err().unwrap().contains("Use at most"));
    }

    #[test]
    fn invalid_drafts_report_the_field_and_position() {
        let mut settings = JULIA.settings();
        settings.recurrence = "z^2 +\nunsupported(c)".into();
        let Err(error) = settings.compile() else {
            panic!("unsupported function compiled");
        };
        assert!(error.contains("Next value"));
        assert!(error.contains("line 2"));
        assert!(error.contains("unsupported"));
    }

    #[test]
    fn all_example_formulas_compile_with_their_slider_defaults() {
        for example in EXAMPLES {
            assert!(example.settings().compile().is_ok(), "{}", example.name);
        }
    }
}

#[cfg(test)]
mod numeric_regression {
    use super::*;
    use crate::fractal::{self, RenderRequest, View};
    #[test]
    #[ignore = "requires a hardware compute adapter"]
    fn scaled_magnitudes_and_negative_powers_match_cpu() {
        let current = AtomicU64::new(1);
        for (seed, rule, radius) in [
            ("1", "log(z*1e-25)-log(1e-25)", 1.5),
            ("1", "abs(z*1.1e-25)/1.1e-25*2", 1.5),
            ("50", "50+z^-32", 100.),
            ("50", "50+z^-24", 100.),
        ] {
            let mut s = QUADRATIC.settings();
            s.seed = seed.into();
            s.recurrence = rule.into();
            s.escape_radius = radius;
            let program = s.compile().unwrap();
            let req = RenderRequest {
                generation: 1,
                width: 8,
                height: 8,
                samples: 1,
                max_iterations: 32,
                camera_aspect: None,
                view: View::default(),
                formula: Some(s.snapshot(&program)),
            };
            let cpu = fractal::render(&req, &current, false).unwrap();
            let gpu = crate::gpu::render(&req, &current, false).unwrap().unwrap();
            assert!(
                cpu.values
                    .iter()
                    .zip(&gpu.values)
                    .all(|(a, b)| (*a < 0.) == (*b < 0.)),
                "{rule}"
            );
        }
    }
    #[test]
    fn decimal_anchors_stay_centred() {
        for n in ["999999.1", "-999999.2", "999999.10000000000000001"] {
            let mut s = QUADRATIC.settings();
            s.seed = format!("(c-({n}))*1e11");
            s.recurrence = "z".into();
            s.escape_radius = 1.;
            let p = s.compile().unwrap();
            let req = RenderRequest {
                generation: 1,
                width: 101,
                height: 101,
                samples: 1,
                max_iterations: 32,
                camera_aspect: None,
                view: View {
                    re: crate::fixed::Fixed::parse(n).unwrap(),
                    zoom: 10.,
                    ..Default::default()
                },
                formula: Some(s.snapshot(&p)),
            };
            req.check_precision().unwrap();
            let field = fractal::render(&req, &AtomicU64::new(1), false).unwrap();
            assert!(field.values[5100] < 0.);
            assert_eq!(field.values[5096], field.values[5104]);
        }
    }
}
