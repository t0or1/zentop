// Performance is a percentage of nominal speed, including turbo above 100%.
pub(super) fn effective_mhz(nominal: u32, current: u32, performance: f64) -> f64 {
    if nominal > 0 && performance <= 400. && performance > 0. {
        nominal as f64 * performance / 100.
    } else if current > 0 {
        current as f64
    } else {
        f64::NAN
    }
}

#[test]
fn clocks_follow_load_and_keep_boost() {
    assert_eq!(effective_mhz(3800, 3800, 50.), 1900.);
    assert_eq!(effective_mhz(3800, 3800, 115.), 4370.);
    assert_eq!(effective_mhz(3800, 2800, f64::NAN), 2800.);
    assert!(effective_mhz(0, 0, 0.).is_nan());
}
