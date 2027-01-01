//! Испытания SQL-гейта (0.8.0-1, §3.5): проверка, что sql-guard.py находит
//! конкатенацию SQL и корректно обрабатывает исключения.

use std::io::Write;
use std::process::Command;

/// Вспомогательная функция: создать временный файл с содержимым.
fn create_temp_file(content: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "sql_gate_test_{}_{}.rs",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut file = std::fs::File::create(&path).expect("создание временного файла");
    file.write_all(content.as_bytes())
        .expect("запись файла");
    path
}

/// SQL-гейт проходит на текущем коде (нет конкатенации).
#[test]
fn sql_guard_passes_on_clean_code() {
    let output = Command::new("python3")
        .arg("scripts/sql-guard.py")
        .output()
        .expect("скрипт sql-guard.py запускается");

    assert!(
        output.status.success(),
        "SQL-гейт должен проходить на чистом коде: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// SQL-гейт находит `sqlx::query(format!`.
#[test]
fn sql_guard_finds_query_format() {
    let path = create_temp_file(
        r#"
use sqlx::PgPool;

async fn bad(pool: &PgPool, table: &str) -> Result<(), sqlx::Error> {
    sqlx::query(format!("SELECT * FROM {}", table))
        .fetch_all(pool)
        .await?;
    Ok(())
}
"#,
    );

    let output = Command::new("python3")
        .args(["scripts/sql-guard.py", path.to_str().unwrap()])
        .output()
        .expect("запуск sql-guard");

    // Удаляем временный файл.
    let _ = std::fs::remove_file(&path);

    assert!(
        !output.status.success(),
        "SQL-гейт должен падать на sqlx::query(format!"
    );
}

/// SQL-гейт находит `sqlx::query_as(format!`.
#[test]
fn sql_guard_finds_query_as_format() {
    let path = create_temp_file(
        r#"
use sqlx::PgPool;

async fn bad(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query_as(format!("SELECT * FROM tasks WHERE id = {}", 1))
        .fetch_all(pool)
        .await?;
    Ok(())
}
"#,
    );

    let output = Command::new("python3")
        .args(["scripts/sql-guard.py", path.to_str().unwrap()])
        .output()
        .expect("запуск sql-guard");

    let _ = std::fs::remove_file(&path);

    assert!(!output.status.success());
}

/// SQL-гейт находит `sqlx::query_scalar(format!`.
#[test]
fn sql_guard_finds_query_scalar_format() {
    let path = create_temp_file(
        r#"
use sqlx::PgPool;

async fn bad(pool: &PgPool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(format!("SELECT COUNT(*) FROM tasks WHERE id = {}", 1))
        .fetch_one(pool)
        .await
}
"#,
    );

    let output = Command::new("python3")
        .args(["scripts/sql-guard.py", path.to_str().unwrap()])
        .output()
        .expect("запуск sql-guard");

    let _ = std::fs::remove_file(&path);

    assert!(!output.status.success());
}

/// SQL-гейт находит `sqlx::raw_sql`.
#[test]
fn sql_guard_finds_raw_sql() {
    let path = create_temp_file(
        r#"
use sqlx::PgPool;

async fn bad(pool: &PgPool) -> Result<(), sqlx::Error> {
    let raw = sqlx::raw_sql("CREATE TABLE test (id int)");
    raw.execute(pool).await?;
    Ok(())
}
"#,
    );

    let output = Command::new("python3")
        .args(["scripts/sql-guard.py", path.to_str().unwrap()])
        .output()
        .expect("запуск sql-guard");

    let _ = std::fs::remove_file(&path);

    assert!(!output.status.success());
}

/// SQL-гейт находит `QueryBuilder`.
#[test]
fn sql_guard_finds_query_builder() {
    let path = create_temp_file(
        r#"
use sqlx::QueryBuilder;

fn bad() -> QueryBuilder<'static, sqlx::Postgres> {
    let mut qb = QueryBuilder::<sqlx::Postgres>::new("SELECT * FROM tasks");
    qb.push("WHERE id = 1");
    qb
}
"#,
    );

    let output = Command::new("python3")
        .args(["scripts/sql-guard.py", path.to_str().unwrap()])
        .output()
        .expect("запуск sql-guard");

    let _ = std::fs::remove_file(&path);

    assert!(!output.status.success());
}

/// SQL-гейт принимает исключение `sql-gate-ok:`.
#[test]
fn sql_guard_allows_exception_comment() {
    let path = create_temp_file(
        r#"
use sqlx::PgPool;

async fn ok_with_comment(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query_as(format!("SELECT * FROM tasks WHERE id = $1")) // sql-gate-ok: это тестовый пример
        .fetch_all(pool)
        .await?;
    Ok(())
}
"#,
    );

    let output = Command::new("python3")
        .args(["scripts/sql-guard.py", path.to_str().unwrap()])
        .output()
        .expect("запуск sql-guard");

    let _ = std::fs::remove_file(&path);

    assert!(
        output.status.success(),
        "SQL-гейт должен принимать sql-gate-ok: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}