use freshgram::events::{InitInfo, MessageEvent};
use freshgram::{Context, Storage};

#[derive(Storage)]
struct Store {
    #[key("count", default)]
    count: i64,
    #[key("last_chat", default)]
    last_chat: i64,
}

#[derive(Default)]
struct CounterPlugin;

#[freshgram::plugin]
impl CounterPlugin {
    #[on_init]
    fn init(&self, ctx: &Context, _info: InitInfo) -> i32 {
        let _ = ctx.log("counter ready");
        0
    }

    #[on_message]
    fn on_message(&self, ctx: &Context, msg: MessageEvent) -> i32 {
        let count = match Store::count(ctx).get() {
            Ok(value) => value + 1,
            Err(error) => {
                let _ = ctx.log("cannot read the counter");
                return 100 + error.kind as i32 + 1;
            }
        };
        if let Err(error) = Store::count(ctx).set(&count) {
            let _ = ctx.log("cannot save the counter");
            return 200 + error.kind as i32 + 1;
        }
        let _ = Store::last_chat(ctx).set(&msg.chat.0);
        count as i32
    }
}
