use freshgram::api::SendOptions;
use freshgram::events::{CommandEvent, Format, InitInfo, MessageEvent};
use freshgram::{Context, Dialog, DialogSchema, Result, SettingOption, Settings, Storage};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, SettingOption)]
enum ReplyStyle {
    #[default]
    #[option(label = "Plain text")]
    Plain,
    #[option(label = "Markdown")]
    Markdown,
}

#[derive(Clone, Default, Settings)]
#[settings(title = "Hello Settings")]
struct Config {
    #[setting(header = "Behavior")]
    #[setting(toggle, label = "Count outgoing messages", default = true, export)]
    count_outgoing: bool,

    #[setting(
        input,
        label = "Greeting prefix",
        placeholder = "Hello",
        default = "Hello"
    )]
    greeting: String,

    #[setting(
        slider(min = 1, max = 100, step = 1),
        label = "Milestone step",
        default = 10
    )]
    milestone: i64,

    #[setting(select, label = "Reply format")]
    style: ReplyStyle,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Stats {
    count: i64,
    last_chat: i64,
}

#[derive(Storage)]
struct Store {
    #[key("stats", default)]
    stats: Stats,
}

#[derive(Dialog)]
#[dialog(title = "Message Stats", mode = "layer")]
struct StatsWindow {
    #[ui(header = "Summary")]
    #[ui(text)]
    summary: String,

    #[ui(progress, label = "Milestone progress")]
    progress: f64,

    #[ui(button(id = "reset", label = "Reset counter", style = "danger"))]
    _reset: (),
}

#[derive(Clone, Default)]
struct HelloPlugin {
    config: Config,
}

#[freshgram::plugin(settings = config)]
impl HelloPlugin {
    #[on_init]
    fn init(&self, ctx: &Context, _info: InitInfo) -> Result<()> {
        ctx.log("hello plugin ready")
    }

    #[on_message]
    fn on_message(&self, ctx: &Context, msg: MessageEvent) -> Result<()> {
        if msg.out && !self.config.count_outgoing {
            return Ok(());
        }
        Store::stats(ctx).update(|stats| {
            stats.count += 1;
            stats.last_chat = msg.chat.0;
        })?;
        Ok(())
    }

    #[on_command("hello", description = "Says hello with the current message count")]
    async fn hello(&self, ctx: &Context, cmd: CommandEvent) -> Result<()> {
        let stats = Store::stats(ctx).get()?;
        let format = match self.config.style {
            ReplyStyle::Plain => Format::Plain,
            ReplyStyle::Markdown => Format::Markdown,
        };
        let text = format!(
            "{}! I have seen {} messages.",
            self.config.greeting, stats.count
        );
        let options = SendOptions {
            format,
            ..SendOptions::default()
        };
        ctx.messages().send_async(cmd.chat, &text, &options).await?;
        ctx.ui().toast("Said hello")
    }

    #[on_command("stats", description = "Opens the message statistics window")]
    fn stats(&self, ctx: &Context, _cmd: CommandEvent) -> Result<()> {
        let stats = Store::stats(ctx).get()?;
        let goal = self.config.milestone.max(1) as f64;
        let window = StatsWindow {
            summary: format!(
                "Total messages: {} (last chat {})",
                stats.count, stats.last_chat
            ),
            progress: (stats.count as f64 / goal).min(1.0),
            _reset: (),
        };
        window.show_window(ctx, "stats")
    }

    #[on_window("stats", item = "reset")]
    fn reset_stats(&self, ctx: &Context) -> Result<()> {
        Store::stats(ctx).delete()?;
        ctx.ui().close_window("stats")?;
        ctx.ui().toast("Counter reset")
    }
}
