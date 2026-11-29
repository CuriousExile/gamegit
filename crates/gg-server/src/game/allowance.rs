//! Monthly manager allowances (spec 6.2, R12).

use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::state::AppState;

/// The UTC calendar month of `now`, as `YYYY-MM`.
pub fn period(now: DateTime<Utc>) -> String {
    now.format("%Y-%m").to_string()
}

/// Grants this month's allowance to every manager that has not received it yet.
/// Returns the number of grants made (including zero grants at the cap).
pub async fn run_once(st: &AppState, now: DateTime<Utc>) -> Result<usize, gg_store::StoreError> {
    let period = period(now);
    let e = &st.config.economy;
    let mut made = 0;
    for (manager, reports) in st.store.managers_with_report_counts().await? {
        if st
            .store
            .grant_allowance(
                manager,
                &period,
                reports,
                e.allowance_per_report,
                e.rollover_months,
            )
            .await?
            .is_some()
        {
            made += 1;
        }
    }
    Ok(made)
}

/// Runs [`run_once`] now and then every hour.
pub fn start(st: &AppState) {
    let st = st.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            match run_once(&st, Utc::now()).await {
                Ok(0) => {}
                Ok(n) => tracing::info!("granted {n} monthly allowances"),
                Err(e) => tracing::error!("granting allowances: {e}"),
            }
        }
    });
}
