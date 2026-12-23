use crate::policy::math::round_and_clamp_percent;
use crate::policy::{PolicyContext, PolicyError};

pub(crate) fn compute_monitor_target_percent(
    monitor: &crate::config::MonitorConfig,
    daylight_factor: f64,
) -> u8 {
    let min_pct = f64::from(monitor.min_pct);
    let max_pct = f64::from(monitor.max_pct);
    let base_percent = min_pct + daylight_factor * (max_pct - min_pct);
    // Gain scales the monitor-local target after the solar/weather curve has
    // been mapped into that monitor's range, then clamps back into min/max.
    let gained_percent = base_percent * monitor.gain;
    round_and_clamp_percent(gained_percent, monitor.min_pct, monitor.max_pct)
}
pub(crate) fn validate_policy_input(input: &PolicyContext) -> Result<(), PolicyError> {
    validate_solar_curve(
        input.config.twilight_elevation_start,
        input.config.day_elevation_full,
    )?;
    let _ = weather_multiplier(input.weather_multiplier)?;
    for monitor in input.monitors {
        validate_monitor(monitor)?;
    }
    Ok(())
}
pub(crate) fn validate_solar_curve(
    twilight_elevation_start_deg: f64,
    day_elevation_full_deg: f64,
) -> Result<(), PolicyError> {
    if !twilight_elevation_start_deg.is_finite()
        || !day_elevation_full_deg.is_finite()
        || twilight_elevation_start_deg >= day_elevation_full_deg
    {
        return Err(PolicyError::InvalidSolarCurve {
            twilight_elevation_start_deg,
            day_elevation_full_deg,
        });
    }

    Ok(())
}
pub(crate) fn weather_multiplier(modifier: Option<f64>) -> Result<f64, PolicyError> {
    match modifier {
        Some(multiplier) if !multiplier.is_finite() || !(0.0..=1.0).contains(&multiplier) => {
            Err(PolicyError::InvalidWeatherModifier {
                daylight_multiplier: multiplier,
            })
        }
        Some(multiplier) => Ok(multiplier),
        None => Ok(1.0),
    }
}
pub(crate) fn weather_multiplier_for_solar_phase(
    modifier: Option<f64>,
    solar_daylight_factor: f64,
) -> Result<f64, PolicyError> {
    let multiplier = weather_multiplier(modifier)?;
    if solar_daylight_factor <= 0.0 {
        Ok(1.0)
    } else {
        Ok(multiplier)
    }
}
pub(crate) fn validate_monitor(monitor: &crate::config::MonitorConfig) -> Result<(), PolicyError> {
    if !monitor.transition_gamma.is_finite() || monitor.transition_gamma <= 0.0 {
        return Err(PolicyError::InvalidMonitorConfig {
            transition_gamma: monitor.transition_gamma,
        });
    }

    if monitor.min_pct > 100 || monitor.max_pct > 100 || monitor.min_pct > monitor.max_pct {
        return Err(PolicyError::InvalidMonitorRange {
            logical_id: monitor.logical_id.clone(),
            min_pct: monitor.min_pct,
            max_pct: monitor.max_pct,
        });
    }

    if !monitor.gain.is_finite() || monitor.gain <= 0.0 {
        return Err(PolicyError::InvalidMonitorGain {
            logical_id: monitor.logical_id.clone(),
            gain: monitor.gain,
        });
    }

    Ok(())
}
