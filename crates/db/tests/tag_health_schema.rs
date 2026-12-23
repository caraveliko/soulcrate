use soulcrate_db::SqliteDb;
use sqlx::Row;

#[tokio::test]
async fn tag_health_tables_exist() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let rows = sqlx::query(
        "SELECT name FROM sqlite_master WHERE type='table' AND name IN ('tag_issues','audit_runs','tag_proposals') ORDER BY name",
    )
    .fetch_all(db.pool())
    .await?;
    let names: Vec<String> = rows.iter().map(|r| r.get::<String, _>("name")).collect();
    assert_eq!(names, vec!["audit_runs", "tag_issues", "tag_proposals"]);
    Ok(())
}
