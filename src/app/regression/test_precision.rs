use super::*;
fn req(seed: &str, rule: &str, zoom: f64) -> RenderRequest {
    let mut s = crate::formula::QUADRATIC.settings();
    s.seed = seed.into();
    s.recurrence = rule.into();
    s.escape_radius = 1.5;
    let p = s.compile().unwrap();
    RenderRequest {
        generation: 1,
        width: 16,
        height: 16,
        samples: 1,
        max_iterations: 32,
        camera_aspect: None,
        view: View {
            re: Fixed::zero(),
            zoom,
            ..Default::default()
        },
        formula: Some(s.snapshot(&p)),
    }
}
fn outside(v: &Rendered) -> usize {
    v.values.iter().filter(|&&x| x >= 0.).count()
}
#[test]
fn nonlinear_offset_cpu() {
    let current = AtomicU64::new(1);
    let r = req("log(1+abs(c)^2)*1e18", "z", 9.);
    r.check_precision().unwrap();
    let observed = outside(&fractal::render(&r, &current, false).unwrap());
    // ln(1+t) differs from t by less than t*t/2 at every sample.
    let expected =
        outside(&fractal::render(&req("abs(c)^2*1e18", "z", 9.), &current, false).unwrap());
    assert_eq!(
        observed, expected,
        "CPU accepted nonlinear cancellation, expected {expected} exterior pixels"
    );
}
#[test]
fn precision_reference_counts() {
    // Independent of the formula VM, its norm implementation and the renderer.
    for (zoom, factor, known) in [(9., 1e18, 136), (4., 134217728., 168)] {
        let step = 3.2 * 10f64.powf(-zoom) / 16.;
        let expected = (0..256)
            .filter(|i| {
                let x = ((*i % 16) as f64 - 7.5) * step;
                let y = ((*i / 16) as f64 - 7.5) * step;
                (x * x + y * y).ln_1p() * factor > 1.5
            })
            .count();
        assert_eq!(expected, known);
        for seed in [
            format!("log(1+abs(c)^2)*{factor}"),
            format!("ln(abs(c)^2+1)*{factor}"),
        ] {
            let r = req(&seed, "z", zoom);
            r.check_precision().unwrap();
            assert_eq!(
                outside(&fractal::render(&r, &AtomicU64::new(1), false).unwrap()),
                expected
            );
            assert!(r.formula.unwrap().gpu_program().is_err());
        }
    }
    let r = req("1", "2*(abs(z+16777216)-16777216)", 0.);
    let result = fractal::render_on(Backend::Gpu, &r, &AtomicU64::new(1), false).unwrap();
    assert!(result.renderer.starts_with("CPU"));
    assert_eq!(outside(&result), 256);
}

#[test]
#[ignore = "requires a hardware compute adapter"]
fn nonlinear_offset_gpu() {
    let control = req("c", "z^2+c", 0.);
    let hardware = crate::gpu::render(&control, &AtomicU64::new(1), false)
        .unwrap()
        .unwrap();
    assert!(hardware.renderer.starts_with("GPU"));
    let current = AtomicU64::new(1);
    let mut mismatch = vec![];
    for (seed, rule, zoom) in [
        ("log(1+abs(c)^2)*134217728", "z", 4.),
        ("1", "2*(abs(z+16777216)-16777216)", 0.),
        ("re(sqrt(-abs(c)))*268435456", "z", 0.),
        ("1", "exp(z*100)/exp(z*100)", 0.),
    ] {
        let r = req(seed, rule, zoom);
        r.check_precision().unwrap();
        let cpu = fractal::render(&r, &current, false).unwrap();
        let actual = fractal::render_on(Backend::Gpu, &r, &current, false).unwrap();
        assert_eq!(outside(&actual), outside(&cpu));
        eprintln!(
            "Normal render path: {} exterior {}",
            actual.renderer,
            outside(&actual)
        );
        match crate::gpu::render(&r, &current, false) {
            Ok(Some(gpu)) => {
                assert_eq!(actual.values, gpu.values);
                let diff = cpu
                    .values
                    .iter()
                    .zip(&gpu.values)
                    .filter(|(a, b)| (**a < 0.) != (**b < 0.))
                    .count();
                println!(
                    "{seed} -> {rule} CPU outside {} GPU outside {} mismatch {diff}",
                    outside(&cpu),
                    outside(&gpu)
                );
                if diff > 0 {
                    mismatch.push((seed, rule, diff));
                }
            }
            Err(e) => println!("{seed} -> {rule} fallback {e}"),
            _ => panic!("unexpected cancellation"),
        }
    }
    assert!(mismatch.is_empty(), "{mismatch:?}");
}
