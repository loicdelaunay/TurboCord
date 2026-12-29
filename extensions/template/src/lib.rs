use turbocord_plugin_sdk::*;

#[derive(Default)]
struct MyPlugin {
    greeted: u32,
}

impl Plugin for MyPlugin {
    fn on_event(&mut self, event: Event) {
        if let Event::Command(command) = event {
            self.greeted += 1;
            let text = format!("{} {} ({})", text_setting("greeting"), command.arguments, self.greeted);
            if let Err(error) = command.reply(&text) {
                log(Level::Warn, &format!("no answer: {error}"));
            }
        }
    }
}

export_plugin!(MyPlugin);
