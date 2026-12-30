//! The font set: Noto Sans for labels before egui's own faces (the proportional family falls back to the fixed-width face,
//! which has arrows it lacks), the document-only reading faces and, once the app has loaded them, the operating system's
//! fallback faces (CJK, symbols) after every family's own faces.

use std::sync::Arc;

use egui::{Context, FontData, FontFamily, FontId};

const LABEL: &str = "label-regular";
const REGULAR: &str = "markdown-regular";
const BOLD: &str = "markdown-bold";

pub fn ready(ctx: &Context) -> bool {
    ctx.fonts(|f| f.definitions().font_data.contains_key(BOLD))
}

/// The system fallback faces, by name, in fallback order.
type Faces = Arc<Vec<(String, Arc<FontData>)>>;

fn installed_id() -> egui::Id {
    egui::Id::NULL.with("markdown-fonts-installed")
}

fn fallbacks_id() -> egui::Id {
    egui::Id::NULL.with("system-fallback-fonts")
}

/// Add the operating system's fallback faces (from `fm_engine::system_fonts`) to every
/// family; they apply from the next frame.
pub fn set_system_fallbacks(ctx: &Context, fonts: Vec<fm_engine::system_fonts::FallbackFont>) {
    if fonts.is_empty() {
        return;
    }
    let faces: Faces = Arc::new(
        fonts
            .into_iter()
            .map(|f| (f.name, Arc::new(FontData::from_owned(f.bytes))))
            .collect(),
    );
    ctx.data_mut(|d| {
        d.insert_temp(fallbacks_id(), faces);
        d.insert_temp(installed_id(), false);
    });
    install(ctx);
}

pub fn install(ctx: &Context) {
    let id = installed_id();
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        LABEL.into(),
        FontData::from_static(fm_content::fonts::LABEL).into(),
    );
    // First, so the faces egui brings only draw what it lacks.
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, LABEL.into());
    if let Some(mono) = fonts
        .families
        .get(&FontFamily::Monospace)
        .and_then(|faces| faces.first())
        .cloned()
    {
        // Names and labels hold arrows and box characters only the fixed-width face draws.
        let labels = fonts.families.entry(FontFamily::Proportional).or_default();
        if !labels.contains(&mono) {
            labels.push(mono);
        }
    }
    let system: Option<Faces> = ctx.data(|d| d.get_temp(fallbacks_id()));
    for (name, data) in system.iter().flat_map(|v| v.iter()) {
        fonts.font_data.insert(name.clone(), data.clone());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.clone());
        }
    }
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in [
        (REGULAR, fm_content::fonts::REGULAR),
        (BOLD, fm_content::fonts::BOLD),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        let mut family = vec![name.into()];
        family.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(id, true));
    ctx.request_repaint();
}

pub fn font(ctx: &Context, size: f32, bold: bool) -> FontId {
    if ready(ctx) {
        FontId::new(
            size,
            FontFamily::Name(if bold { BOLD } else { REGULAR }.into()),
        )
    } else {
        // Fonts installed after another widget laid out text activate next pass.
        FontId::proportional(size)
    }
}
