//! TEMP: byte-level probe of EVAL through redis-rs. Delete after diagnosis.
use redis::cmd;

#[tokio::main]
async fn main() {
    let client = redis::Client::open("redis://127.0.0.1:6379").unwrap();
    let mut conn = client.get_multiplexed_async_connection().await.unwrap();

    let claim = r#"if redis.call('SET', KEYS[1], '1', 'NX', 'PX', ARGV[1]) then return true else return false end"#;
    let key = format!("probe:dedup:{}", uuid::Uuid::new_v4());

    let v1: redis::Value = cmd("EVAL")
        .arg(claim)
        .arg(1)
        .arg(&key)
        .arg(60_000i64)
        .query_async(&mut conn)
        .await
        .unwrap();
    println!("raw EVAL #1 (i64) => {v1:?}");

    let v2: redis::Value = cmd("EVAL")
        .arg(claim)
        .arg(1)
        .arg(&key)
        .arg("60000")
        .query_async(&mut conn)
        .await
        .unwrap();
    println!("raw EVAL #2 (string) => {v2:?}");

    let claim_ml = r"
if redis.call('SET', KEYS[1], '1', 'NX', 'PX', ARGV[1]) then
  return true
else
  return false
end
";
    let v3: redis::Value = cmd("EVAL")
        .arg(claim_ml)
        .arg(1)
        .arg(&key)
        .arg(60_000i64)
        .query_async(&mut conn)
        .await
        .unwrap();
    println!("raw EVAL #3 (multi-line, i64) => {v3:?}");

    let ttl: i64 = cmd("PTTL").arg(&key).query_async(&mut conn).await.unwrap();
    println!("PTTL => {ttl}");

    let mut send_script = redis::Script::new(include_str!("send_limits_script.txt"));
    let mut peek_script = redis::Script::new(include_str!("peek_script.txt"));
    let chat = 660000001i64;
    let user = 660000002i64;
    let ck = format!("send:chat:{chat}");
    let uk = format!("send:user:{user}");
    let keys: Vec<String> = cmd("KEYS")
        .arg("send:*")
        .query_async(&mut conn)
        .await
        .unwrap();
    if !keys.is_empty() {
        cmd("DEL")
            .arg(&keys)
            .query_async::<i64>(&mut conn)
            .await
            .unwrap();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let member = uuid::Uuid::new_v4().to_string();

    let mut inv = send_script.key(&ck).key(&uk).key("send:global");
    inv.arg(1u64)
        .arg(1000u64)
        .arg(2u64)
        .arg(300_000u64)
        .arg(30u64)
        .arg(1000u64)
        .arg(now)
        .arg(&member);
    let r: Result<(i64, i64), _> = inv.invoke_async(&mut conn).await;
    println!("Script SEND (u64 args) #1 => {r:?}");

    let mut p = peek_script.key(&ck).key(&uk).key("send:global");
    p.arg(1u64)
        .arg(1000u64)
        .arg(2u64)
        .arg(300_000u64)
        .arg(30u64)
        .arg(1000u64)
        .arg(now);
    let r2: Result<(i64, i64), _> = p.invoke_async(&mut conn).await;
    println!("Script PEEK after reserve => {r2:?}");

    let zc: i64 = cmd("ZCARD").arg(&ck).query_async(&mut conn).await.unwrap();
    let ttl: i64 = cmd("PTTL").arg(&ck).query_async(&mut conn).await.unwrap();
    println!("ZCARD={zc} PTTL={ttl}");
}
