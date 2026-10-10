//! TEMP probe: call the real lib paths + raw EVAL, print everything. Delete me.
use plannir::bot::limits::SendLimits;
use redis::Client;
use redis::cmd;
use std::error::Error;
use uuid::Uuid;

const CLAIM_DEDUP: &str = r"
if redis.call('SET', KEYS[1], '1', 'NX', 'PX', ARGV[1]) then
  return true
else
  return false
end
";

#[tokio::test]
async fn probe_all() -> Result<(), Box<dyn Error>> {
    let client = Client::open("redis://127.0.0.1:6379")?;
    let mut conn = client.get_multiplexed_async_connection().await?;

    // clean send:*
    let keys: Vec<String> = cmd("KEYS").arg("send:*").query_async(&mut conn).await?;
    if !keys.is_empty() {
        cmd("DEL").arg(&keys).query_async::<i64>(&mut conn).await?;
    }

    // --- claim_dedup: real lib + raw EVAL ---
    let limits = SendLimits::new(client.clone());
    let dk = Uuid::new_v4().to_string();
    let lib1 = limits
        .claim_dedup(&dk, std::time::Duration::from_secs(60))
        .await
        .map(|b| b.to_string())
        .unwrap_or_else(|e| format!("ERR {e}"));
    println!("PROBE claim_dedup #1 => {lib1}");
    let key = format!("send:dedup:{dk}");
    let raw1: redis::Value = cmd("EVAL")
        .arg(CLAIM_DEDUP)
        .arg(1)
        .arg(&key)
        .arg(60_000i64)
        .query_async(&mut conn)
        .await?;
    println!("PROBE raw CLAIM_DEDUP #1 => {raw1:?}");
    let lib2 = limits
        .claim_dedup(&dk, std::time::Duration::from_secs(60))
        .await
        .map(|b| b.to_string())
        .unwrap_or_else(|e| format!("ERR {e}"));
    println!("PROBE claim_dedup #2 => {lib2}");
    let raw2: redis::Value = cmd("EVAL")
        .arg(CLAIM_DEDUP)
        .arg(1)
        .arg(&key)
        .arg(60_000i64)
        .query_async(&mut conn)
        .await?;
    println!("PROBE raw CLAIM_DEDUP #2 => {raw2:?}");

    // --- allow_fail_open: real lib + raw PEEK ---
    let keys: Vec<String> = cmd("KEYS").arg("send:*").query_async(&mut conn).await?;
    if !keys.is_empty() {
        cmd("DEL").arg(&keys).query_async::<i64>(&mut conn).await?;
    }
    let chat = 777000001i64;
    let user = 777000002i64;
    let r1 = limits.check_and_reserve(chat, user).await;
    println!("PROBE reserve #1 => {r1:?}");
    let peek = limits.allow_fail_open(chat, user).await;
    println!("PROBE allow_fail_open after reserve => {peek:?}");
    // raw: read zcard + oldest score
    let zc: i64 = cmd("ZCARD")
        .arg(format!("send:chat:{chat}"))
        .query_async(&mut conn)
        .await?;
    let oldest: Vec<redis::Value> = cmd("ZRANGE")
        .arg(format!("send:chat:{chat}"))
        .arg(0)
        .arg(0)
        .arg("WITHSCORES")
        .query_async(&mut conn)
        .await?;
    println!("PROBE chat ZCARD={zc} oldest={oldest:?}");
    let ttl: i64 = cmd("PTTL")
        .arg(format!("send:chat:{chat}"))
        .query_async(&mut conn)
        .await?;
    println!("PROBE chat PTTL={ttl}");

    Ok(())
}
