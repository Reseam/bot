use sqlx::sqlite::SqlitePoolOptions;

use super::*;

#[tokio::test]
async fn a_failing_fix_alerts_once_when_the_third_person_reports_it() -> Result<()> {
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await?;
    sqlx::migrate!().run(&db).await?;

    let mut alerted = Vec::new();
    for user in [1, 1, 2, 3, 3, 4] {
        let (user_id, thread_id) = (serenity::UserId::new(user), serenity::ChannelId::new(user));
        let threads = record_failure(&db, "Use Samsung TV", user_id, thread_id).await?;
        alerted.extend(threads.map(|threads| (user, threads.len())));
    }

    assert_eq!(alerted, [(3, FAILURES_TO_ALERT)]);
    Ok(())
}
