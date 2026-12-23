pub fn compute_smoothstep_daylight_factor(
    current_elevation: f64,
    plateau_elevation: f64,
    night_elevation: f64,
    transition_gamma: f64,
) -> f64 {
    let linear = compute_linear_smoothstep(current_elevation, plateau_elevation, night_elevation);
    apply_gamma(linear, transition_gamma)
}

fn compute_linear_smoothstep(
    current_elevation: f64,
    plateau_elevation: f64,
    night_elevation: f64,
) -> f64 {
    if current_elevation >= plateau_elevation {
        return 1.0;
    }
    if current_elevation <= night_elevation {
        return 0.0;
    }

    let t = (current_elevation - night_elevation) / (plateau_elevation - night_elevation);
    t * t * (3.0 - 2.0 * t)
}

pub fn apply_gamma(factor: f64, transition_gamma: f64) -> f64 {
    factor.powf(transition_gamma)
}
pub(crate) fn round_and_clamp_percent(value: f64, min_pct: u8, max_pct: u8) -> u8 {
    value
        .round()
        .clamp(f64::from(min_pct), f64::from(max_pct))
        .clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_summer_plateau_is_respected() {
        // The plateau has already been resolved to 15.0 by the day schedule.
        let plateau = 15.0;
        let twilight = -6.0;
        let gamma = 1.0;
        let current_elevation = 40.0;

        let factor =
            compute_smoothstep_daylight_factor(current_elevation, plateau, twilight, gamma);
        assert!(
            (factor - 1.0).abs() < f64::EPSILON,
            "Factor should be exactly 1.0 when elevation is above plateau. Got: {factor}"
        );
    }

    #[test]
    fn test_smoothstep_midpoint_is_half() {
        let plateau = 15.0;
        let twilight = -6.0;
        let gamma = 1.0;
        let current_elevation = 4.5; // Exactly halfway between 15.0 and -6.0

        let factor =
            compute_smoothstep_daylight_factor(current_elevation, plateau, twilight, gamma);
        assert!(
            (factor - 0.5).abs() < f64::EPSILON,
            "Factor should be exactly 0.5 at the mathematical midpoint. Got: {factor}"
        );
    }

    #[test]
    fn test_winter_adaptation_lowers_plateau() {
        let zenith: f64 = 10.0; // Winter solstice simulation
        let config_plateau: f64 = 15.0;
        let twilight: f64 = -6.0;
        let gamma: f64 = 1.0;
        let current_elevation: f64 = 10.0;

        let effective_plateau = config_plateau.min(zenith).max(twilight + 0.1);

        let factor = compute_smoothstep_daylight_factor(
            current_elevation,
            effective_plateau,
            twilight,
            gamma,
        );
        assert!(
            (factor - 1.0).abs() < f64::EPSILON,
            "Factor should be exactly 1.0 when sun reaches its winter peak of 10.0. Got: {factor}"
        );
    }
}
