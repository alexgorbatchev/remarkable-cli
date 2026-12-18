use crate::{
    error::{Result, ResultExt, create_dirs, message, read_file, write_file},
    output::Output,
};
use clap::{ValueEnum, builder::PossibleValue};
use std::{io::Write, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Remarkable2,
    PaperPro,
    PaperProMove,
}

impl Profile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Remarkable2 => "remarkable2",
            Self::PaperPro => "paper-pro",
            Self::PaperProMove => "paper-pro-move",
        }
    }
}

impl ValueEnum for Profile {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Remarkable2, Self::PaperPro, Self::PaperProMove]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.as_str()))
    }
}

impl From<Profile> for remarkable_ink::CanvasProfile {
    fn from(value: Profile) -> Self {
        match value {
            Profile::Remarkable2 => Self::Remarkable2,
            Profile::PaperPro => Self::PaperPro,
            Profile::PaperProMove => Self::PaperProMove,
        }
    }
}

impl From<Profile> for remarkable_render::DeviceProfile {
    fn from(value: Profile) -> Self {
        match value {
            Profile::Remarkable2 => Self::Remarkable2,
            Profile::PaperPro => Self::PaperPro,
            Profile::PaperProMove => Self::PaperProMove,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl Orientation {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Portrait => "portrait",
            Self::Landscape => "landscape",
        }
    }
}

impl ValueEnum for Orientation {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Portrait, Self::Landscape]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.as_str()))
    }
}

impl From<Orientation> for remarkable_ink::Orientation {
    fn from(value: Orientation) -> Self {
        match value {
            Orientation::Portrait => Self::Portrait,
            Orientation::Landscape => Self::Landscape,
        }
    }
}

impl From<Orientation> for remarkable_render::Orientation {
    fn from(value: Orientation) -> Self {
        match value {
            Orientation::Portrait => Self::Portrait,
            Orientation::Landscape => Self::Landscape,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    Paper,
    White,
    Transparent,
}

impl Background {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Paper => "paper",
            Self::White => "white",
            Self::Transparent => "transparent",
        }
    }
}

impl ValueEnum for Background {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Paper, Self::White, Self::Transparent]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.as_str()))
    }
}

impl From<Background> for remarkable_render::Background {
    fn from(value: Background) -> Self {
        match value {
            Background::Paper => Self::Paper,
            Background::White => Self::White,
            Background::Transparent => Self::Transparent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TracePreset {
    LineArt,
    PencilSketch,
    Painterly,
    ColorWash,
}

impl TracePreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LineArt => "line-art",
            Self::PencilSketch => "pencil-sketch",
            Self::Painterly => "painterly",
            Self::ColorWash => "color-wash",
        }
    }
}

impl ValueEnum for TracePreset {
    fn value_variants<'a>() -> &'a [Self] {
        &[
            Self::LineArt,
            Self::PencilSketch,
            Self::Painterly,
            Self::ColorWash,
        ]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.as_str()))
    }
}

impl From<TracePreset> for remarkable_ink::TracePreset {
    fn from(value: TracePreset) -> Self {
        match value {
            TracePreset::LineArt => Self::LineArt,
            TracePreset::PencilSketch => Self::PencilSketch,
            TracePreset::Painterly => Self::Painterly,
            TracePreset::ColorWash => Self::ColorWash,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitMode {
    Contain,
    Cover,
}

impl FitMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Contain => "contain",
            Self::Cover => "cover",
        }
    }
}

impl ValueEnum for FitMode {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Contain, Self::Cover]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.as_str()))
    }
}

impl From<FitMode> for remarkable_ink::FitMode {
    fn from(value: FitMode) -> Self {
        match value {
            FitMode::Contain => Self::Contain,
            FitMode::Cover => Self::Cover,
        }
    }
}

pub struct CompileOptions<'a> {
    pub scene: &'a Path,
    pub output: &'a Path,
    pub layer: Option<&'a str>,
    pub patch: Option<&'a Path>,
}

pub struct RenderOptions<'a> {
    pub input: &'a Path,
    pub output: &'a Path,
    pub profile: Profile,
    pub orientation: Orientation,
    pub dpi: Option<i32>,
    pub background: Background,
    pub grid: bool,
    pub margins: bool,
    pub layers: Vec<String>,
    pub crop: Option<remarkable_render::CropRegion>,
}

pub struct SwatchOptions<'a> {
    pub output: &'a Path,
    pub profile: Profile,
    pub orientation: Orientation,
}

pub struct TraceOptions<'a> {
    pub image: &'a Path,
    pub output: &'a Path,
    pub preset: TracePreset,
    pub profile: Profile,
    pub orientation: Orientation,
    pub fit: FitMode,
    pub max_strokes: Option<usize>,
    pub max_points: Option<usize>,
    pub seed: Option<u64>,
}

fn write_output(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        create_dirs(parent, "creating output directory")?;
    }
    write_file(path, data)
}

fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((width, height))
}

pub fn compile(options: CompileOptions<'_>, output: &Output, out: &mut dyn Write) -> Result<()> {
    match (options.layer, options.patch) {
        (Some(_), None) | (None, Some(_)) => {
            return Err(message("--layer and --patch must be provided together"));
        }
        _ => {}
    }
    let scene_bytes = read_file(options.scene)?;
    let scene_text = std::str::from_utf8(&scene_bytes)
        .map_err(|error| message(format!("scene JSON is not valid UTF-8: {error}")))?;
    let scene = remarkable_ink::InkScene::from_json(scene_text).context("parsing scene JSON")?;

    if let (Some(layer_name), Some(patch_path)) = (options.layer, options.patch) {
        let existing = read_file(patch_path)?;
        let mut compiled_layer = scene
            .compile_layer(layer_name)
            .context(format!("compiling layer {layer_name:?}"))?;
        let mut within_budget = true;
        if let Some(budget) = &scene.budget {
            let mut single = vec![compiled_layer];
            let layer_report = remarkable_ink::apply_stroke_budget(
                &mut single,
                budget,
                scene.profile,
                scene.orientation,
            )
            .context("applying stroke budget")?;
            within_budget = layer_report.within_budget;
            compiled_layer = single.pop().expect("single compiled layer");
        }
        let patched = remarkable_ink::patch_rm_layer(&existing, compiled_layer)
            .context("patching stroke layer")?;
        write_output(options.output, &patched)?;
        let layers = remarkable_ink::extract_layers_from_rm(&patched)
            .context("inspecting patched stroke file")?;
        let stroke_count: usize = layers.iter().map(|layer| layer.strokes.len()).sum();
        let point_count: usize = layers
            .iter()
            .flat_map(|layer| &layer.strokes)
            .map(|stroke| stroke.line.points.len())
            .sum();
        if let Some(budget) = &scene.budget {
            if let Some(max_strokes) = budget.max_strokes
                && stroke_count > max_strokes
            {
                within_budget = false;
            }
            if let Some(max_points) = budget.max_points
                && point_count > max_points
            {
                within_budget = false;
            }
            if let Some(max_bytes) = budget.max_bytes
                && patched.len() > max_bytes
            {
                within_budget = false;
            }
        }
        output.key_values(
            out,
            &[
                ("output", options.output.display().to_string()),
                ("layer", layer_name.to_string()),
                ("layers", layers.len().to_string()),
                ("strokes", stroke_count.to_string()),
                ("points", point_count.to_string()),
                ("bytes", patched.len().to_string()),
                ("within_budget", within_budget.to_string()),
            ],
        )?;
        return Ok(());
    }

    let compiled = scene.compile().context("compiling scene")?;
    write_output(options.output, compiled.as_bytes())?;
    output.key_values(
        out,
        &[
            ("output", options.output.display().to_string()),
            ("layers", compiled.report.layer_count.to_string()),
            ("strokes", compiled.report.final_strokes.to_string()),
            ("points", compiled.report.final_points.to_string()),
            ("bytes", compiled.as_bytes().len().to_string()),
            ("within_budget", compiled.report.within_budget.to_string()),
        ],
    )?;
    Ok(())
}

pub fn render(options: RenderOptions<'_>, output: &Output, out: &mut dyn Write) -> Result<()> {
    let bytes = read_file(options.input)?;
    let mut render_options = remarkable_render::RenderOptions::for_device(
        options.profile.into(),
        options.orientation.into(),
    )
    .with_background(options.background.into());
    if let Some(dpi) = options.dpi {
        render_options = render_options.with_dpi(f64::from(dpi));
    }
    if options.grid {
        render_options = render_options.with_grid(remarkable_render::GridOverlay::default());
    }
    if options.margins {
        render_options = render_options.with_margins(remarkable_render::MarginOverlay::default());
    }
    if !options.layers.is_empty() {
        render_options = render_options.with_layers(options.layers);
    }
    if let Some(crop) = options.crop {
        render_options = render_options.with_crop(crop);
    }
    let png = remarkable_render::render_rm_to_png(&bytes, &render_options)
        .context("rendering stroke file")?;
    write_output(options.output, &png)?;
    output.status(
        out,
        "ok",
        &format!("Rendered strokes to {}", options.output.display()),
    )?;
    let mut pairs = vec![("output", options.output.display().to_string())];
    if let Some((width, height)) = png_dimensions(&png) {
        pairs.push(("width", width.to_string()));
        pairs.push(("height", height.to_string()));
    }
    pairs.push(("bytes", png.len().to_string()));
    output.key_values(out, &pairs)?;
    Ok(())
}

pub fn swatch(options: SwatchOptions<'_>, output: &Output, out: &mut dyn Write) -> Result<()> {
    let generated = remarkable_ink::generate_calibration_swatch(
        options.profile.into(),
        options.orientation.into(),
    )
    .context("generating calibration swatch")?;
    write_output(options.output, generated.as_bytes())?;
    output.key_values(
        out,
        &[
            ("output", options.output.display().to_string()),
            ("profile", options.profile.as_str().to_string()),
            ("orientation", options.orientation.as_str().to_string()),
            ("layers", generated.layer_names.len().to_string()),
            ("layer_names", generated.layer_names.join(",")),
            ("strokes", generated.stroke_count.to_string()),
            ("points", generated.point_count.to_string()),
            ("bytes", generated.as_bytes().len().to_string()),
        ],
    )?;
    Ok(())
}

pub fn trace(options: TraceOptions<'_>, output: &Output, out: &mut dyn Write) -> Result<()> {
    let mut trace_options =
        remarkable_ink::TraceOptions::for_preset(options.profile.into(), options.preset.into())
            .orientation(options.orientation.into())
            .fit_mode(options.fit.into());
    if let Some(max_strokes) = options.max_strokes {
        trace_options.budget.max_strokes = Some(max_strokes);
    }
    if let Some(max_points) = options.max_points {
        trace_options.budget.max_points = Some(max_points);
    }
    if let Some(seed) = options.seed {
        trace_options.seed = seed;
    }
    std::fs::metadata(options.image).context(format!("open {}", options.image.display()))?;
    let traced = remarkable_ink::trace_image_file(options.image, &trace_options)
        .context(format!("tracing image {}", options.image.display()))?;
    write_output(options.output, traced.as_bytes())?;
    let layer_names: Vec<&str> = traced
        .layers()
        .iter()
        .map(|layer| layer.name.as_str())
        .collect();
    let report = traced.report();
    output.key_values(
        out,
        &[
            ("output", options.output.display().to_string()),
            ("preset", options.preset.as_str().to_string()),
            ("profile", options.profile.as_str().to_string()),
            ("orientation", options.orientation.as_str().to_string()),
            ("layers", report.layer_count.to_string()),
            ("layer_names", layer_names.join(",")),
            ("strokes", report.final_strokes.to_string()),
            ("points", report.final_points.to_string()),
            ("bytes", traced.as_bytes().len().to_string()),
            ("within_budget", report.within_budget.to_string()),
        ],
    )?;
    Ok(())
}
