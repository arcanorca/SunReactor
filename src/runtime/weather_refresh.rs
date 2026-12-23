use crate::weather;

#[derive(Debug, Clone, Default)]
pub struct WeatherRefreshState {
    pub next_refresh_at_epoch_s: Option<u64>,
    pub last_attempted_at_epoch_s: Option<u64>,
    pub consecutive_failures: u32,
    pub last_error: Option<String>,
}

impl super::orchestrator::DaemonRuntime {
    /// Reads what the weather worker last published. Never asks for a request:
    /// those come from an explicit refresh, a weather settings change or a
    /// system resume.
    pub(super) fn refresh_weather_modifier(&mut self, now_epoch_s: u64) -> Option<f64> {
        if !self.config.weather.enabled {
            return None;
        }

        if let Some(service) = self.weather_engine.latest_status() {
            // A newly started worker is Loading before it has published its
            // first result. Keep a valid persisted snapshot during that gap so
            // policy does not abruptly fall back to pure solar input.
            let snapshot = service
                .snapshot
                .clone()
                .or_else(|| self.state.weather.clone());
            if let Some(snapshot) = snapshot.as_ref() {
                self.state.weather = Some(snapshot.clone());
            }

            self.weather_refresh.next_refresh_at_epoch_s = service.next_refresh_at_epoch_s;
            self.weather_refresh.last_attempted_at_epoch_s = service.last_attempted_at_epoch_s;
            self.weather_refresh.consecutive_failures = service.consecutive_failures;
            self.weather_refresh.last_error = service.last_error;

            return snapshot.as_ref().and_then(|snapshot| {
                weather::snapshot_modifier(&self.config.weather, snapshot, now_epoch_s)
            });
        }

        self.state.weather.as_ref().and_then(|snapshot| {
            weather::snapshot_modifier(&self.config.weather, snapshot, now_epoch_s)
        })
    }
}
