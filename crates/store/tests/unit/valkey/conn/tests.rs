use bakawatch_store::valkey::conn::*;
use redis::aio::ConnectionLike;

/// Fake connection: fails `EVALSHA` with `NOSCRIPT` once, then answers
/// `7` to everything. Proves [`eval_on`] sends the hash first and
/// falls back to `EVAL` on `NOSCRIPT`.
struct NoscriptOnce {
    sha_seen: bool,
    eval_seen: bool,
}

impl ConnectionLike for NoscriptOnce {
    fn req_packed_command<'a>(
        &'a mut self,
        cmd: &'a redis::Cmd,
    ) -> redis::RedisFuture<'a, redis::Value> {
        Box::pin(async move {
            let packed = cmd.get_packed_command();
            if packed.windows(7).any(|w| w == b"EVALSHA") {
                self.sha_seen = true;
                if !self.eval_seen {
                    return Err(redis::RedisError::from((
                        redis::ErrorKind::Server(redis::ServerErrorKind::NoScript),
                        "NOSCRIPT no script, please use EVAL",
                    )));
                }
            } else {
                self.eval_seen = true;
            }
            Ok(redis::Value::Int(7))
        })
    }

    fn req_packed_commands<'a>(
        &'a mut self,
        _pipeline: &'a redis::Pipeline,
        _offset: usize,
        _count: usize,
    ) -> redis::RedisFuture<'a, Vec<redis::Value>> {
        Box::pin(async move { Ok(Vec::new()) })
    }

    fn get_db(&self) -> i64 {
        0
    }
}

#[tokio::test]
async fn eval_falls_back_to_eval_on_noscript() {
    let mut conn = NoscriptOnce {
        sha_seen: false,
        eval_seen: false,
    };
    let value: i64 = eval_on(&mut conn, "return 7", &[], &[])
        .await
        .expect("eval");
    assert_eq!(value, 7);
    assert!(conn.sha_seen, "EVALSHA must be tried first");
    assert!(conn.eval_seen, "NOSCRIPT must fall back to EVAL");
}
