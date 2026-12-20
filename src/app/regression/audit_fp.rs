#[cfg(test)]
mod p6audit_fp {
    use super::*;
    fn r(seed: &str, rule: &str, zoom: f64, real: &str) -> RenderRequest {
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
                re: Fixed::parse(real).unwrap(),
                zoom,
                ..Default::default()
            },
            formula: Some(s.snapshot(&p)),
        }
    }
    fn count(r: &RenderRequest, b: Backend) -> usize {
        let img = fractal::render_on(b, r, &AtomicU64::new(1), false).unwrap();
        let n = img.values.iter().filter(|&&x| x >= 0.).count();
        eprintln!("P6 precision {:?} exterior {} on {}", b, n, img.renderer);
        n
    }
    fn ln_reference(zoom: f64, mult: f64) -> usize {
        let d = 3.2 * 10f64.powf(-zoom) / 16.;
        (0..256)
            .filter(|i| {
                let x = ((*i % 16) as f64 - 7.5) * d;
                let y = ((*i / 16) as f64 - 7.5) * d;
                ((x * x + y * y) * 0.5).ln_1p() * mult > 1.5
            })
            .count()
    }
    #[test]
    fn equivalent_logarithm_in_recurrence() {
        let reference = ln_reference(9., 2e18);
        assert_eq!(reference, 136);
        let stable = r("0", "log(1+abs(c)^2/2)*2e18", 9., "0");
        stable.check_precision().unwrap();
        assert_eq!(count(&stable, Backend::Cpu), reference);
        let v = r("0", "log((2+abs(c)^2)/2)*2e18", 9., "0");
        if v.check_precision().is_ok() {
            assert_eq!(
                count(&v, Backend::Cpu),
                reference,
                "scaled log in recurrence must evaluate correctly or warn"
            );
        }
    }
    #[test]
    fn scaled_log_gpu_requires_correct_result_or_fallback() {
        let reference = ln_reference(4., 268435456.);
        assert_eq!(reference, 168);
        let v = r("0", "log((2+abs(c)^2)/2)*268435456", 4., "0");
        v.check_precision().unwrap();
        assert_eq!(count(&v, Backend::Cpu), reference);
        assert_eq!(count(&v, Backend::Gpu), reference);
    }
    #[test]
    fn nonzero_centre_power_avoids_spurious_rejection() {
        let v = r("(abs(c)^2+1-2)*1e9", "z", 9., "1");
        // Independent displacement: (1+x)^2 + y^2 - 1 = 2x+x²+y².
        let d = 3.2e-9 / 16.;
        let reference = (0..256)
            .filter(|i| {
                let x = ((*i % 16) as f64 - 7.5) * d;
                let y = ((*i / 16) as f64 - 7.5) * d;
                (2. * x + x * x + y * y).abs() * 1e9 > 1.5
            })
            .count();
        eprintln!(
            "P6 nonzero power analytic exterior {reference}, check {:?}",
            v.check_precision()
        );
        assert_eq!(reference, 128);
        let control = r("(abs(c)*abs(c)+1-2)*1e9", "z", 9., "1");
        control.check_precision().unwrap();
        assert_eq!(count(&control, Backend::Cpu), reference);
        v.check_precision()
            .expect("unit-centred c squared has nonzero derivative");
        assert_eq!(count(&v, Backend::Cpu), reference);
    }
    #[test]
    fn uniform_recurrence_double_precision_cancellation() {
        let v = r("1", "2*(abs(z+1e17)-1e17)", 0., "0");
        // z_1 = 2*(abs(1 + 10^17) - 10^17) = 2 > 1.5 everywhere
        if v.check_precision().is_ok() {
            assert_eq!(count(&v, Backend::Cpu), 256);
        }
    }
    #[test]
    fn large_exponential_ratio_gpu() {
        let v = r("exp(100*c)/exp(100*c)", "z", 0., "0");
        // real exponent in [-150,150]; ratio is 1.
        v.check_precision().unwrap();
        assert_eq!(count(&v, Backend::Cpu), 0);
        assert_eq!(count(&v, Backend::Gpu), 0);
    }
}
