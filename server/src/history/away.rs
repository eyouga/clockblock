//! Time away for devices from before it was recorded
//! ([ADR 0055](../../../docs/adr/0055-away-log.md)). They take every stretch
//! as use, so what they get has it cut out, as their own have.

use std::collections::HashMap;

use clockblock_model::away::{AWAY_AFTER_MS, Away, absences};
use clockblock_model::history::{LONGEST_MS, LogStretch, Stretch, What};
use clockblock_model::ids::UserId;
use clockblock_model::usage::Spans;
use tokio_postgres::GenericClient;
use uuid::Uuid;

use super::what;
use crate::db::DbError;

/// What was in front while someone was there. What was cut keeps its id:
/// with another start it is another stretch. Up to three minutes too much
/// can stay where an absence had only begun when a device asked.
pub(super) async fn cut_out(
    db: &impl GenericClient,
    user: UserId,
    rows: Vec<LogStretch>,
) -> Result<Vec<LogStretch>, DbError> {
    let from = rows.iter().map(|s| s.stretch.start_ms).min();
    let to = rows.iter().map(|s| s.stretch.end_ms).max();
    let (Some(from), Some(to)) = (from, to) else {
        return Ok(rows);
    };
    let mut away: HashMap<Uuid, Vec<Away>> = HashMap::new();
    // One before: whether a short one counts can depend on its neighbours.
    let found = db
        .query(
            "SELECT l.log, s.kind, s.target, s.start_ms, s.end_ms FROM history_logs l \
             JOIN history_stretches s ON s.log_no = l.no \
             WHERE l.user_id = $1 AND s.kind = 'away' AND s.end_ms > $2 AND s.start_ms <= $3",
            &[&user.0, &(from - LONGEST_MS), &to],
        )
        .await?;
    for r in &found {
        if let What::Away(reason) = what(r.get("kind"), r.get("target")) {
            let one = (reason, r.get("start_ms"), r.get("end_ms"));
            away.entry(r.get("log")).or_default().push(one);
        }
    }
    let away: HashMap<Uuid, Spans> = away
        .into_iter()
        .map(|(log, a)| {
            let counted = absences(a, AWAY_AFTER_MS).into_iter();
            let spans: Vec<_> = counted.map(|(_, start, end)| (start, end)).collect();
            (log, Spans::from(spans))
        })
        .collect();
    let nobody = Spans::default();
    let there = |s: LogStretch| {
        let spans = away.get(&s.log).unwrap_or(&nobody);
        let parts = spans.outside(s.stretch.start_ms, s.stretch.end_ms);
        parts.into_iter().map(move |(start_ms, end_ms)| LogStretch {
            log: s.log,
            stretch: Stretch {
                start_ms,
                end_ms,
                ..s.stretch.clone()
            },
        })
    };
    Ok(rows.into_iter().flat_map(there).collect())
}
