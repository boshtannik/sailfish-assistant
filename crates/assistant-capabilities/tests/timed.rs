use std::sync::{Arc, Mutex};

use assistant_capabilities::{
    CommandRunner, TimedBackend, TimerBackend, TimerCreateArgs, TimerIdArgs, TimerStore,
};
use assistant_contract::ErrorCode;
use serde_json::Value;

#[derive(Clone)]
struct FakeEvent {
    cookie: u64,
    application: String,
    creator: String,
    title: String,
    event_type: String,
    time_of_day: u64,
    created_date: u64,
}

#[derive(Default)]
struct FakeState {
    events: Vec<FakeEvent>,
    next_cookie: u64,
    calls: Vec<Vec<String>>,
    fail: bool,
}

struct FakeRunner {
    state: Arc<Mutex<FakeState>>,
}

impl CommandRunner for FakeRunner {
    fn run(&self, _program: &str, args: &[String]) -> Result<String, String> {
        let mut state = self.state.lock().unwrap();
        state.calls.push(args.to_vec());
        if state.fail {
            return Err("simulated timed failure".to_string());
        }
        if args == ["--info"] {
            let mut out = String::new();
            for event in &state.events {
                out.push_str(&format!(
                    "Cookie {}\n  APPLICATION = '{}'\n  TITLE = '{}'\n  createdDate = '{}'\n  creator = '{}'\n  timeOfDayWithSeconds = '{}'\n  type = '{}'\n  Tick: 0 (inactive)\n",
                    event.cookie,
                    event.application,
                    event.title,
                    event.created_date,
                    event.creator,
                    event.time_of_day,
                    event.event_type
                ));
            }
            return Ok(out);
        }
        if let Some(event_spec) = args.iter().find_map(|arg| arg.strip_prefix("-e")) {
            let mut app = String::new();
            let mut creator = String::new();
            let mut title = String::new();
            let mut event_type = String::new();
            let mut time_of_day = String::new();
            let mut created_date = String::new();
            for part in event_spec.split(';') {
                if let Some(v) = part.strip_prefix("APPLICATION=") {
                    app = v.to_string();
                } else if let Some(v) = part.strip_prefix("creator=") {
                    creator = v.to_string();
                } else if let Some(v) = part.strip_prefix("TITLE=") {
                    title = v.to_string();
                } else if let Some(v) = part.strip_prefix("type=") {
                    event_type = v.to_string();
                } else if let Some(v) = part.strip_prefix("timeOfDayWithSeconds=") {
                    time_of_day = v.to_string();
                } else if let Some(v) = part.strip_prefix("createdDate=") {
                    created_date = v.to_string();
                }
            }
            let cookie = state.next_cookie;
            state.next_cookie += 1;
            state.events.push(FakeEvent {
                cookie,
                application: app,
                creator,
                title,
                event_type,
                time_of_day: time_of_day.parse().unwrap_or(0),
                created_date: created_date.parse().unwrap_or(0),
            });
            return Ok(format!("event added, cookie is {cookie}\n"));
        }
        if let Some(cookie) = args.iter().find_map(|arg| arg.strip_prefix("-c")) {
            let cookie: u64 = cookie.parse().unwrap_or(0);
            let before = state.events.len();
            state.events.retain(|event| event.cookie != cookie);
            return Ok(format!(
                "cookie {cookie} deleted = {}\n",
                state.events.len() != before
            ));
        }
        Ok(String::new())
    }
}

fn fake_backend(state: Arc<Mutex<FakeState>>) -> TimedBackend {
    TimedBackend::with_runner(
        "sailfish_assistant",
        "timedclient-qt5",
        Box::new(FakeRunner { state }),
    )
}

fn data(result: Result<Value, assistant_contract::ToolError>) -> Value {
    match result {
        Ok(value) => value,
        Err(error) => panic!("expected success, got {error:?}"),
    }
}

#[test]
fn timed_backend_create_list_get_cancel() {
    let state = Arc::new(Mutex::new(FakeState {
        next_cookie: 42,
        ..FakeState::default()
    }));
    let mut store = TimerStore::with_backend(Box::new(fake_backend(state.clone())));

    let created = data(store.create(TimerCreateArgs {
        title: "Tea".into(),
        duration_seconds: 300,
    }));
    assert_eq!(created["timer"]["id"], "timed:42");
    assert_eq!(created["timer"]["title"], "Tea");
    assert_eq!(created["timer"]["duration_seconds"], 300);
    assert_eq!(created["timer"]["kind"], "countdown");
    assert_eq!(created["timer"]["label"], "\"Tea\" (5 minutes)");

    let listed = data(store.list());
    assert_eq!(listed["timers"].as_array().unwrap().len(), 1);
    assert_eq!(listed["timers"][0]["id"], "timed:42");
    assert_eq!(listed["timers"][0]["duration_seconds"], 300);
    assert_eq!(listed["timers"][0]["kind"], "countdown");
    assert_eq!(listed["timers"][0]["label"], "\"Tea\" (5 minutes)");

    let got = data(store.get(TimerIdArgs {
        id: "timed:42".into(),
    }));
    assert_eq!(got["timer"]["title"], "Tea");

    let cancelled = data(store.cancel(TimerIdArgs {
        id: "timed:42".into(),
    }));
    assert_eq!(cancelled["cancelled"], true);

    assert_eq!(
        store
            .get(TimerIdArgs {
                id: "timed:42".into()
            })
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert!(data(store.list())["timers"].as_array().unwrap().is_empty());

    {
        let state = state.lock().unwrap();
        let calls = &state.calls;
        assert!(calls.iter().any(|args| args == &["--info".to_string()]));
        assert!(calls.iter().any(|args| args.iter().any(|arg| {
            arg.starts_with("-eAPPLICATION=nemoalarms;")
                && arg.contains("TITLE=Tea;")
                && arg.contains("type=countdown;")
                && arg.contains("timeOfDayWithSeconds=300;")
                && arg.contains("creator=sailfish_assistant;")
                && arg.contains("ticker=300")
        })));
        assert!(calls.iter().any(|args| args == &["-c42".to_string()]));
        assert!(calls
            .iter()
            .any(|args| args == &["-x".to_string(), "jolla-clock".to_string()]));
    }

    let alarm = data(store.create_alarm("Wake up", 6, 30, 0, 3600));
    assert_eq!(alarm["timer"]["title"], "Wake up");
    assert_eq!(alarm["timer"]["duration_seconds"], 3600);
    assert_eq!(alarm["timer"]["kind"], "alarm");
    assert_eq!(alarm["timer"]["alarm_time_seconds"], 23400);
    assert_eq!(alarm["timer"]["label"], "wake-up alarm at 06:30");

    let all = data(store.list());
    assert_eq!(all["timers"].as_array().unwrap().len(), 1);
    let alarms_only = data(store.list_alarms());
    let alarms = alarms_only["alarms"].as_array().unwrap();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0]["kind"], "alarm");
    assert_eq!(alarms[0]["alarm_time_seconds"], 23400);
    assert_eq!(alarms[0]["label"], "wake-up alarm at 06:30");
    assert!(data(store.list_timers())["timers"]
        .as_array()
        .unwrap()
        .is_empty());
    let alarm_id = alarm["timer"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        store
            .get_timer(TimerIdArgs {
                id: alarm_id.clone()
            })
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        store
            .cancel_timer(TimerIdArgs {
                id: alarm_id.clone()
            })
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let got = data(store.get_alarm(TimerIdArgs {
        id: alarm_id.clone(),
    }));
    assert_eq!(got["alarm"]["label"], "wake-up alarm at 06:30");
    let cancelled_alarm = data(store.cancel_alarm(TimerIdArgs { id: alarm_id }));
    assert_eq!(cancelled_alarm["label"], "wake-up alarm at 06:30");
    let state = state.lock().unwrap();
    let alarm_call = state
        .calls
        .iter()
        .find(|args| {
            args.iter()
                .any(|arg| arg.starts_with("-e") && arg.contains("TITLE=Wake up;"))
        })
        .unwrap();
    assert!(alarm_call
        .iter()
        .any(|arg| arg == "-rhour=6;minute=30;everyDayOfWeek;everyDayOfMonth;everyMonth"));
    assert!(alarm_call.iter().any(|arg| {
        arg.contains("type=clock;")
            && arg.contains("timeOfDayWithSeconds=23400;")
            && arg.contains("singleShot;")
            && arg.contains("creator=sailfish_assistant")
    }));
}

#[test]
fn timed_backend_rejects_unsafe_titles_and_maps_errors() {
    let state = Arc::new(Mutex::new(FakeState::default()));
    let mut backend = fake_backend(state.clone());
    let error = backend.create("Bad;Title", 10).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(state.lock().unwrap().calls.is_empty());

    let error = backend.get("not-a-timed-id").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);

    state.lock().unwrap().fail = true;
    let error = backend.list().unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
}
