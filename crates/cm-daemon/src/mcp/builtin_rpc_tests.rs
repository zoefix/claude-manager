use std::time::Duration;

use pretty_assertions::assert_eq;
use tokio::time::Instant;

use super::super::builtin_progress::{BEAT, BEATS_FOR};
use super::super::pipe::testing::{self, Program};
use super::*;

/// Echoes its arguments. `slow` waits until cancelled; `wait` answers after `seconds`; `tell`
/// says `say` first. Every call reports whether its answer got out.
struct Echo {
    answered: mpsc::UnboundedSender<(String, bool)>,
}

#[async_trait]
impl Tools for Echo {
    fn definitions(&self) -> Value {
        json!([{"name": "echo"}])
    }

    async fn call(&self, name: String, arguments: Value, progress: Progress) -> Value {
        let (answered, watched, called) = (self.answered.clone(), progress.clone(), name.clone());
        tokio::spawn(async move {
            let is_written = watched.answered().await;
            // Said after the call is over: never written.
            watched.tell("late");
            let _ = answered.send((called, is_written));
        });
        let seconds = Duration::from_secs(arguments["seconds"].as_u64().unwrap_or(0));
        match name.as_str() {
            "slow" => std::future::pending::<()>().await,
            "tell" => {
                progress.tell(arguments["say"].as_str().unwrap_or_default());
                tokio::time::sleep(seconds).await;
            }
            "wait" => tokio::time::sleep(seconds).await,
            _ => {}
        }
        answer(Ok(json!({"tool": name, "arguments": arguments})))
    }
}

const SETTINGS: Settings = Settings {
    name: "cm-test",
    instructions: "test",
    max_line: 1024,
    max_calls: 2,
    busy: "too many calls",
};

struct Served {
    program: Program,
    cancel: CancellationToken,
    serving: tokio::task::JoinHandle<()>,
    answered: mpsc::UnboundedReceiver<(String, bool)>,
}

fn start() -> Served {
    let (pipe, program) = testing::pipe();
    let cancel = CancellationToken::new();
    let (answered, heard) = mpsc::unbounded_channel();
    let serving = tokio::spawn({
        let cancel = cancel.clone();
        async move { serve(&SETTINGS, Arc::new(Echo { answered }), pipe, cancel).await }
    });
    Served {
        program,
        cancel,
        serving,
        answered: heard,
    }
}

async fn write(program: &Program, text: &str) {
    program
        .writes
        .send(Bytes::from(format!("{text}\n")))
        .await
        .unwrap();
}

async fn read(program: &mut Program) -> Value {
    read_within(program, Duration::from_secs(5)).await
}

/// The next line, within `time`: of a paused clock, longer than anything the test waits for.
async fn read_within(program: &mut Program, time: Duration) -> Value {
    let message = tokio::time::timeout(time, program.reads.recv())
        .await
        .expect("an answer in time");
    let Some(ToGuest::Data(bytes)) = message else {
        panic!("expected an answer");
    };
    serde_json::from_slice(&bytes).unwrap()
}

const LONG: Duration = Duration::from_secs(24 * 60 * 60);

fn called(id: u32, name: &str, arguments: &Value, token: Option<Value>) -> String {
    let mut params = json!({"name": name, "arguments": arguments});
    if let Some(token) = token {
        params["_meta"] = json!({"progressToken": token});
    }
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params}).to_string()
}

#[tokio::test]
async fn negotiates_the_version_and_lists_the_tools() {
    let Served {
        mut program,
        cancel,
        ..
    } = start();
    write(
        &program,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
    )
    .await;
    let answer = read(&mut program).await;
    assert_eq!(answer["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(answer["result"]["serverInfo"]["name"], "cm-test");
    assert_eq!(
        answer["result"]["capabilities"]["tools"]["listChanged"],
        false
    );
    write(
        &program,
        r#"{"jsonrpc":"2.0","id":"x","method":"initialize","params":{"protocolVersion":"1999"}}"#,
    )
    .await;
    assert_eq!(
        read(&mut program).await["result"]["protocolVersion"],
        PROTOCOL_VERSIONS[0]
    );
    write(
        &program,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    )
    .await;
    assert_eq!(
        read(&mut program).await["result"]["tools"][0]["name"],
        "echo"
    );
    write(&program, r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#).await;
    assert_eq!(read(&mut program).await["result"], json!({}));
    cancel.cancel();
}

#[tokio::test]
async fn calls_tools_and_refuses_what_is_not_json_rpc() {
    let Served {
        mut program,
        cancel,
        ..
    } = start();
    write(
        &program,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"echo","arguments":{"a":1}}}"#,
    )
    .await;
    let answer = read(&mut program).await;
    assert_eq!(answer["id"], 5);
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap(),
        json!({"tool": "echo", "arguments": {"a": 1}})
    );
    write(&program, "not json").await;
    assert_eq!(read(&mut program).await["error"]["code"], PARSE_ERROR);
    write(&program, r#"{"jsonrpc":"2.0","id":6,"method":"nope"}"#).await;
    assert_eq!(read(&mut program).await["error"]["code"], METHOD_NOT_FOUND);
    write(
        &program,
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#,
    )
    .await;
    assert_eq!(read(&mut program).await["error"]["code"], INVALID_PARAMS);
    write(&program, &format!(r#"{{"x":"{}"}}"#, "y".repeat(2000))).await;
    let answer = read(&mut program).await;
    assert_eq!(answer["error"]["code"], INVALID_REQUEST);
    assert_eq!(answer["error"]["message"], "the request is too large");
    cancel.cancel();
}

#[tokio::test]
async fn limits_running_calls_and_cancels_them() {
    let Served {
        mut program,
        cancel,
        mut answered,
        ..
    } = start();
    let slow = |id: u32| called(id, "slow", &Value::Null, None);
    write(&program, &slow(1)).await;
    write(&program, &slow(1)).await;
    assert_eq!(
        read(&mut program).await["error"]["message"],
        "a call with this id is still running"
    );
    write(&program, &slow(2)).await;
    write(&program, &slow(3)).await;
    let answer = read(&mut program).await;
    assert_eq!(answer["id"], 3);
    assert_eq!(answer["result"]["isError"], true);
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap(),
        json!({"error": "too many calls"})
    );
    write(
        &program,
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
    )
    .await;
    assert_eq!(
        answered.recv().await,
        Some(("slow".into(), false)),
        "a cancelled call's answer is lost"
    );
    write(&program, &slow(3)).await;
    write(&program, r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#).await;
    assert_eq!(
        read(&mut program).await["id"],
        9,
        "the cancelled call made room"
    );
    cancel.cancel();
}

#[tokio::test]
async fn calls_past_the_limit_are_refused_without_closing_the_connection() {
    let Served {
        mut program,
        cancel,
        ..
    } = start();
    let slow = |id: u32| called(id, "slow", &Value::Null, None);
    write(&program, &slow(1)).await;
    write(&program, &slow(2)).await;
    for id in 3..=(MAX_BAD_LINES + 10) {
        write(&program, &slow(id)).await;
        assert_eq!(read(&mut program).await["result"]["isError"], true);
    }
    write(&program, r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#).await;
    assert_eq!(read(&mut program).await["id"], "p");
    cancel.cancel();
}

#[tokio::test]
async fn too_many_bad_lines_close_the_connection() {
    let Served {
        mut program,
        serving,
        ..
    } = start();
    for _ in 0..=MAX_BAD_LINES {
        write(&program, "{}").await;
        let _ = read(&mut program).await;
    }
    tokio::time::timeout(Duration::from_secs(5), serving)
        .await
        .expect("the connection closes")
        .unwrap();
}

#[test]
fn a_call_asks_to_hear_by_a_string_or_a_number() {
    use super::super::builtin_progress::token;
    let meta = |token: Value| json!({"name": "echo", "_meta": {"progressToken": token}});
    assert_eq!(token(&meta(json!("p-1"))), Some(json!("p-1")));
    assert_eq!(token(&meta(json!(7))), Some(json!(7)));
    for odd in [json!(null), json!(true), json!({"a": 1}), json!([1])] {
        assert_eq!(token(&meta(odd.clone())), None, "{odd}");
    }
    assert_eq!(token(&meta(json!("x".repeat(257)))), None);
    assert_eq!(token(&json!({"name": "echo"})), None);
    assert_eq!(token(&json!({"name": "echo", "_meta": {}})), None);
}

/// A client that gives up on silence keeps waiting for a long call.
#[tokio::test(start_paused = true)]
async fn a_call_that_asks_to_hear_says_it_is_alive_every_minute() {
    let Served {
        mut program,
        cancel,
        mut answered,
        ..
    } = start();
    let started = Instant::now();
    write(
        &program,
        &called(1, "wait", &json!({"seconds": 150}), Some(json!("p1"))),
    )
    .await;
    for count in 1..=2_u64 {
        let beat = read_within(&mut program, LONG).await;
        assert_eq!(
            beat,
            json!({"jsonrpc": "2.0", "method": "notifications/progress",
                "params": {"progressToken": "p1", "progress": count}})
        );
        assert_eq!(started.elapsed().as_secs(), BEAT.as_secs() * count);
    }
    let answer = read_within(&mut program, LONG).await;
    assert_eq!(answer["id"], 1);
    assert_eq!(started.elapsed().as_secs(), 150);
    assert_eq!(answered.recv().await, Some(("wait".into(), true)));
    // The answer ends it: nothing more of it comes, not even what its tool says later.
    tokio::time::sleep(BEAT * 3).await;
    write(&program, r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#).await;
    assert_eq!(read(&mut program).await["id"], 2);
    cancel.cancel();
}

#[tokio::test(start_paused = true)]
async fn a_call_that_does_not_ask_hears_nothing_before_its_answer() {
    let Served {
        mut program,
        cancel,
        ..
    } = start();
    let started = Instant::now();
    write(&program, &called(4, "wait", &json!({"seconds": 150}), None)).await;
    let answer = read_within(&mut program, LONG).await;
    assert_eq!(answer["id"], 4);
    assert_eq!(started.elapsed().as_secs(), 150);
    cancel.cancel();
}

/// What the tool says counts up with the beats, and a minute of silence runs from it.
#[tokio::test(start_paused = true)]
async fn what_a_tool_says_is_told_and_the_beat_says_it_again() {
    let Served {
        mut program,
        cancel,
        ..
    } = start();
    let started = Instant::now();
    write(
        &program,
        &called(
            2,
            "tell",
            &json!({"seconds": 90, "say": "1/3: t00001 merged"}),
            Some(json!(9)),
        ),
    )
    .await;
    let said = read_within(&mut program, LONG).await;
    assert_eq!(
        said["params"],
        json!({"progressToken": 9, "progress": 1, "message": "1/3: t00001 merged"})
    );
    let beat = read_within(&mut program, LONG).await;
    assert_eq!(
        beat["params"],
        json!({"progressToken": 9, "progress": 2, "message": "1/3: t00001 merged"})
    );
    assert_eq!(started.elapsed().as_secs(), BEAT.as_secs());
    assert_eq!(read_within(&mut program, LONG).await["id"], 2);
    cancel.cancel();
}

/// A call that runs for hours is more likely stuck: after a while it stops saying it is alive.
#[tokio::test(start_paused = true)]
async fn the_beats_stop_after_a_while() {
    let Served {
        mut program,
        cancel,
        mut answered,
        ..
    } = start();
    let started = Instant::now();
    write(
        &program,
        &called(3, "slow", &Value::Null, Some(json!("p3"))),
    )
    .await;
    let beats = BEATS_FOR.as_secs() / BEAT.as_secs();
    for count in 1..=beats {
        let beat = read_within(&mut program, LONG).await;
        assert_eq!(beat["params"]["progress"], count);
    }
    assert_eq!(started.elapsed().as_secs(), BEATS_FOR.as_secs());
    tokio::time::sleep(BEAT * 10).await;
    write(&program, r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#).await;
    assert_eq!(read(&mut program).await["id"], 4, "no beat came since");
    write(
        &program,
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}"#,
    )
    .await;
    assert_eq!(answered.recv().await, Some(("slow".into(), false)));
    cancel.cancel();
}

/// A cancelled call says nothing more, and a call of the connection that ends is lost.
#[tokio::test(start_paused = true)]
async fn a_call_that_is_cancelled_or_cut_off_is_silent_and_unanswered() {
    let Served {
        mut program,
        cancel,
        serving,
        mut answered,
    } = start();
    write(&program, &called(1, "slow", &Value::Null, Some(json!("a")))).await;
    write(&program, &called(2, "slow", &Value::Null, Some(json!("b")))).await;
    // Both run before one is cancelled; a call cancelled before it ran never calls its tool.
    tokio::time::sleep(Duration::from_secs(1)).await;
    write(
        &program,
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
    )
    .await;
    assert_eq!(answered.recv().await, Some(("slow".into(), false)));
    let beat = read_within(&mut program, LONG).await;
    assert_eq!(
        beat["params"]["progressToken"], "b",
        "only the other one beats"
    );
    cancel.cancel();
    serving.await.unwrap();
    assert_eq!(answered.recv().await, Some(("slow".into(), false)));
}

#[tokio::test]
async fn tells_the_client_when_the_tools_it_listed_change() {
    let (pipe, mut program) = testing::pipe();
    let cancel = CancellationToken::new();
    let (changed, changes) = watch::channel(0u64);
    let (answered, _heard) = mpsc::unbounded_channel();
    tokio::spawn({
        let cancel = cancel.clone();
        async move {
            serve_changing(
                &SETTINGS,
                Arc::new(Echo { answered }),
                pipe,
                cancel,
                Some(changes),
            )
            .await;
        }
    });
    write(
        &program,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    )
    .await;
    assert_eq!(
        read(&mut program).await["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    write(
        &program,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    )
    .await;
    assert_eq!(read(&mut program).await["id"], 2);
    changed.send_replace(1);
    assert_eq!(
        read(&mut program).await,
        json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})
    );
    cancel.cancel();
}

/// Answers with what the client says beside the arguments.
struct Beside;

#[async_trait]
impl Tools for Beside {
    fn definitions(&self) -> Value {
        json!([])
    }

    async fn call(&self, _: String, _: Value, _: Progress) -> Value {
        answer(Err("nothing was said beside them".to_owned()))
    }

    async fn call_with(&self, _: String, _: Value, meta: Value, _: Progress) -> Value {
        answer(Ok(meta))
    }
}

#[tokio::test]
async fn a_tool_hears_what_is_said_beside_the_arguments() {
    let (pipe, mut program) = testing::pipe();
    let cancel = CancellationToken::new();
    tokio::spawn({
        let cancel = cancel.clone();
        async move { serve(&SETTINGS, Arc::new(Beside), pipe, cancel).await }
    });
    for meta in [json!({"callId": "c-1", "threadId": "t-1"}), Value::Null] {
        let mut params = json!({"name": "any", "arguments": {}});
        if !meta.is_null() {
            params["_meta"] = meta.clone();
        }
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params});
        write(&program, &call.to_string()).await;
        assert_eq!(read(&mut program).await["result"], answer(Ok(meta)));
    }
    cancel.cancel();
}
