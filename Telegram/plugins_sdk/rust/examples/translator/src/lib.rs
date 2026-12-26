use freshgram::events::TranslateRequest;
use freshgram::{Context, Result};

#[derive(Clone, Default)]
struct DemoTranslator;

#[freshgram::plugin]
impl DemoTranslator {
    #[on_translate(name = "Demo Translator", languages = ["en", "ru"], max_chars = 4096)]
    async fn translate(&self, ctx: &Context, req: TranslateRequest) -> Result<Vec<String>> {
        let _ = ctx.log(&format!(
            "translating {} items to {}",
            req.items.len(),
            req.to
        ));
        let translated = req
            .items
            .into_iter()
            .map(|text| format!("[{}] {text}", req.to))
            .collect();
        Ok(translated)
    }
}
