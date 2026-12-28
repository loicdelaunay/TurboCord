//! A plugin that misbehaves on request, driven by the arguments of `/run`.

use std::hint::black_box;
use turbocord_plugin_sdk::*;

#[derive(Default)]
struct Guest {
    count: u32,
    memory: Vec<Vec<u8>>,
    last: Option<Command>,
}

fn say(text: impl std::fmt::Debug) {
    log(Level::Info, &format!("{text:?}"));
}

fn spin() {
    let mut i = 0u64;
    loop {
        i = black_box(i.wrapping_add(1));
    }
}

#[allow(unconditional_recursion)]
fn recurse(depth: u64) -> u64 {
    black_box(recurse(black_box(depth + 1)) + 1)
}

fn request(url: &str) -> HttpRequest {
    HttpRequest { method: HttpMethod::Get, url: url.into(), headers: vec![], body: vec![] }
}

impl Plugin for Guest {
    fn init(&mut self) {
        log(Level::Debug, "init");
    }

    fn on_event(&mut self, event: Event) {
        let command = match event {
            Event::Command(command) => command,
            Event::HttpResponse(response) => {
                say(&response.outcome.map(|r| (r.status, String::from_utf8_lossy(&r.body).into_owned())));
                if let Some(command) = self.last.take() {
                    say(command.send("from the answer"));
                }
                return;
            }
            Event::Timer => {
                say(("timer", self.last.as_ref().map(|c| send_message(c.channel, "late", c.activation))));
                return;
            }
            Event::MessageCreate(message) => {
                match message.content.as_str() {
                    "loop" => spin(),
                    "panic" => panic!("asked to"),
                    _ => {}
                }
                // An ordinary event authorizes nothing, whatever the token.
                for activation in 0..5 {
                    say(send_message(message.channel, "spam", activation));
                }
                return;
            }
            Event::SettingsChanged => {
                say((language(), setting("mode"), setting("absent")));
                return;
            }
            _ => return,
        };
        let id = command.channel;
        match command.arguments.split_once(' ').unwrap_or((&command.arguments, "")) {
            ("loop", _) => spin(),
            ("bomb", _) => loop {
                self.memory.push(vec![1; 1 << 20]);
            },
            ("grow", mb) => self.memory.push(vec![1; mb.parse::<usize>().unwrap() << 20]),
            ("recurse", _) => say(recurse(0)),
            ("panic", _) => panic!("asked to"),
            ("copy", _) => {
                let line = Label::text("x".repeat(1 << 20));
                say(decorate(Target::Channel(id), Some(&Decoration { lines: vec![line; 4], ..Decoration::default() })));
            }
            ("count", _) => {
                self.count += 1;
                say(self.count);
            }
            ("send", text) => {
                say(command.send(text));
                say(command.send("again"));
            }
            ("elsewhere", _) => {
                say(send_message(Id { snowflake: id.snowflake + 1, ..id }, "elsewhere", command.activation))
            }
            ("everything", _) => {
                say(decorate(Target::Channel(id), None));
                say(forget_message(id));
                say(show_local_message(id, "local"));
                say(send_message(id, "remote", command.activation));
                say(toast("toast"));
                say(notify("title", "body"));
                say(fetch(&request("https://api.example.com/")).map(drop));
                say(storage_get("key"));
                say(storage_set("key", Some("value")));
                say(storage_keys());
            }
            ("fetch", url) => {
                say(fetch(&request(url)).map(drop));
                self.last = Some(command);
            }
            ("store", value) => say(storage_set("key", Some(value))),
            ("load", _) => say(storage_get("key")),
            ("fill", _) => {
                let value = "x".repeat(100 << 10);
                let stored = (0..20).take_while(|i| storage_set(&i.to_string(), Some(&value)).is_ok()).count();
                say(("stored", stored));
            }
            ("decorations", first) => {
                let decoration = Decoration { tooltip: Some("x".into()), ..Decoration::default() };
                let first = first.parse::<u64>().unwrap();
                let all = first..first + 1000;
                let drawn = all
                    .take_while(|n| decorate(Target::Channel(Id { snowflake: *n, ..id }), Some(&decoration)).is_ok());
                say(("drawn", drawn.count()));
            }
            ("toasts", _) => say(("toasts", (0..100).take_while(|_| toast("hey").is_ok()).count())),
            ("timer", _) => {
                set_timer(Some(1));
                self.last = Some(command);
            }
            (other, _) => say(("unknown", other)),
        }
    }

    fn on_delete(&mut self, deletion: Deletion) -> DeleteDecision {
        match deletion.message.content.as_str() {
            "loop" => {
                spin();
                DeleteDecision::Remove
            }
            "keep" => DeleteDecision::Keep(Decoration::default()),
            _ => DeleteDecision::Remove,
        }
    }
}

export_plugin!(Guest);
