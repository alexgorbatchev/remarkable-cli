use crate::{numbers, stroke, validation as v};
use clap::{
    Arg, ArgAction, Command,
    builder::{StringValueParser, TypedValueParser},
};
use cli_command_kit::{HelpOptions, Mode};
pub const ALERT: &str =
    "ALERT: Agents must read `AGENT=1 remarkable skill` before using this tool.";
#[derive(Clone)]
struct UsageParser<P>(P);
impl<P: TypedValueParser> TypedValueParser for UsageParser<P> {
    type Value = P::Value;
    fn parse_ref(
        &self,
        command: &Command,
        arg: Option<&Arg>,
        value: &std::ffi::OsStr,
    ) -> std::result::Result<Self::Value, clap::Error> {
        self.0.parse_ref(command, arg, value).map_err(|mut error| {
            error.insert(
                clap::error::ContextKind::Usage,
                clap::error::ContextValue::StyledStr(command.clone().render_usage()),
            );
            error
        })
    }
}
fn validated<T: Send + Sync + Clone + 'static>(
    parse: fn(&str) -> std::result::Result<T, String>,
) -> impl TypedValueParser<Value = T> {
    UsageParser(StringValueParser::new().try_map(move |value: String| parse(&value)))
}
fn value_enum<T: clap::ValueEnum + Send + Sync + Clone + 'static>()
-> impl TypedValueParser<Value = T> {
    UsageParser(clap::builder::EnumValueParser::<T>::new())
}
fn group(name: &str, about: &str) -> Command {
    Command::new(name.to_owned())
        .about(about.to_owned())
        .disable_help_subcommand(true)
}
fn positional(name: &str, parser: fn(&str) -> std::result::Result<String, String>) -> Arg {
    Arg::new(name.to_owned())
        .required(true)
        .value_parser(validated(parser))
}
fn text(name: &str, default: &str, about: &str) -> Arg {
    Arg::new(name.to_owned())
        .long(name.to_owned())
        .allow_hyphen_values(true)
        .default_value(default.to_owned())
        .help(about.to_owned())
}
fn checked(
    name: &str,
    parser: fn(&str) -> std::result::Result<String, String>,
    about: &str,
) -> Arg {
    Arg::new(name.to_owned())
        .long(name.to_owned())
        .allow_hyphen_values(true)
        .value_parser(validated(parser))
        .help(about.to_owned())
}
fn boolean(name: &str, about: &str) -> Arg {
    Arg::new(name.to_owned())
        .long(name.to_owned())
        .action(ArgAction::Set)
        .num_args(0..=1)
        .require_equals(true)
        .default_missing_value("true")
        .default_value("false")
        .value_parser(validated(numbers::boolean))
        .help(about.to_owned())
}
fn page(about: &str) -> Arg {
    text("page", "0", about).value_parser(validated(v::index))
}
fn dpi(about: &str) -> Arg {
    text("dpi", "200", about).value_parser(validated(numbers::dpi))
}
fn id() -> Arg {
    positional("id-or-name", |s| Ok(s.into()))
}
pub fn raw_command() -> Command {
    let auth = group(
        "auth",
        "Manage reMarkable Cloud authentication and device pairing",
    )
    .subcommand(
        Command::new("pair")
            .about("Pair device using one-time code from my.remarkable.com")
            .arg(positional("code", v::pairing_code)),
    )
    .subcommand(Command::new("status").about("Check connection status to reMarkable Cloud API"))
    .subcommand(Command::new("token").about("Print current active bearer user token"));
    let doc = group("doc", "Inspect, browse, and export documents and notebooks")
        .subcommand(
            Command::new("list")
                .about("List documents and folders in reMarkable Cloud")
                .arg(text("folder", "", "Filter items by parent folder ID"))
                .arg(text("type", "", "Filter items by type (DocumentType, CollectionType)"))
                .arg(text("query", "", "Filter items matching title substring").short('q'))
                .arg(
                    text("limit", "0", "Maximum number of items to return")
                        .value_parser(validated(numbers::integer)),
                ),
        )
        .subcommand(Command::new("tree").about("Display virtual folder and document hierarchy as a tree"))
        .subcommand(
            Command::new("inspect")
                .about("Display detailed document metadata and page structure")
                .arg(id())
                .arg(boolean("pages", "Include page-by-page stroke presence listing")),
        )
        .subcommand(
            Command::new("search")
                .about("Search document text and return matching 0-based page indexes")
                .arg(id())
                .arg(positional("query", v::query))
                .arg(boolean("word", "Match the query only as whole words")),
        )
        .subcommand(
            Command::new("links")
                .about("List internal and external hyperlinks on a document page")
                .arg(id())
                .arg(page("Page index to inspect links from (0-based)")),
        )
        .subcommand(
            Command::new("cat")
                .about("Stream document page content (pdf, rm strokes, svg, or text) to stdout")
                .arg(id())
                .arg(page("Page index to extract (0-based)"))
                .arg(
                    text("format", "svg", "Output format (pdf, text, rm, svg)")
                        .value_parser(validated(v::cat_format)),
                ),
        )
        .subcommand(
            Command::new("render")
                .about("Render document page with strokes to a high-resolution PNG")
                .arg(id())
                .arg(page("Page index to render (0-based)"))
                .arg(dpi("Rendering resolution DPI"))
                .arg(
                    checked("output", v::nonempty, "Destination path for PNG image")
                        .short('o')
                        .required(true),
                ),
        )
        .subcommand(
            Command::new("sync")
                .about("Synchronize document pages (png, svg, or rm) to a local directory")
                .arg(id())
                .arg(
                    text("output-dir", ".", "Output directory for exported pages")
                        .short('o')
                        .value_parser(validated(v::nonempty)),
                )
                .arg(
                    text("format", "png", "Page format (png, svg, rm)")
                        .value_parser(validated(v::sync_format)),
                )
                .arg(dpi("Rendering resolution DPI for PNGs"))
                .arg(boolean("force", "Force re-export even if page already exists").short('f')),
        )
        .subcommand(
            Command::new("archive")
                .about("Save a complete native document backup with verification evidence")
                .arg(id())
                .arg(
                    checked("output", v::nonempty, "Required destination ZIP path; existing paths are preserved")
                        .short('o')
                        .required(true),
                ),
        )
        .subcommand(
            Command::new("import")
                .about("Import native handwriting into initialized pages of an existing document")
                .arg(positional("destination-uuid", v::uuid))
                .arg(checked(
                    "mapping",
                    v::nonempty,
                    "Required JSON file mapping native stroke paths to 0-based destination pages (optional expected_sha256 enables compare-and-swap replacement)",
                ).required(true)),
        )
        .subcommand(
            Command::new("push")
                .about("Push a local v6 .rm stroke file onto an initialized page of a document")
                .arg(id())
                .arg(positional("file.rm", v::nonempty))
                .arg(
                    Arg::new("page")
                        .long("page")
                        .allow_hyphen_values(true)
                        .required(true)
                        .value_parser(validated(v::index))
                        .help("Required destination page index (0-based)"),
                )
                .arg(boolean(
                    "replace",
                    "Replace existing strokes on the destination page using compare-and-swap",
                )),
        )
        .subcommand(
            Command::new("create")
                .about("Create a blank native notebook in reMarkable Cloud")
                .arg(checked("title", v::title, "Required display title; existing titles in the destination folder are rejected").required(true))
                .arg(
                    text("folder", "", "Destination folder UUID (default: root)")
                        .value_parser(validated(v::folder)),
                )
                .arg(
                    text("pages", "1", "Number of initialized blank pages (1-816)")
                        .value_parser(validated(v::page_count)),
                )
                .arg(
                    text("orientation", "portrait", "Page orientation (portrait, landscape)")
                        .value_parser(validated(v::orientation)),
                )
                .arg(
                    text("template", "Blank", "Page template name")
                        .value_parser(validated(v::template)),
                )
                .arg(checked("evidence", v::evidence, "Required new JSON recovery path; its parent directory must exist").required(true)),
        )
        .subcommand(
            Command::new("upload")
                .about("Upload a local PDF as a separate cloud document")
                .arg(positional("pdf", v::nonempty))
                .arg(checked("title", v::title, "Required display title; existing titles in the destination folder are rejected").required(true))
                .arg(
                    text("folder", "", "Destination folder UUID (default: root)")
                        .value_parser(validated(v::folder)),
                )
                .arg(checked("evidence", v::evidence, "Required new JSON recovery path; its parent directory must exist").required(true))
                .arg(boolean(
                    "initialize-pages",
                    "Create native page IDs for every PDF page (at most 816) so doc import and doc settings transfer need no tablet open first",
                )),
        )
        .subcommand(
            Command::new("upload-check")
                .about("Freshly check a creation or upload's saved identity and bytes without retrying")
                .arg(positional("evidence", v::nonempty)),
        )
        .subcommand(
            group("settings", "Manage document tags and view settings").subcommand(
                Command::new("transfer")
                    .about("Copy mapped tags and view settings to a separate document")
                    .arg(positional("source-uuid", v::uuid))
                    .arg(positional("destination-uuid", v::uuid))
                    .arg(checked("mapping", v::nonempty, "Required JSON array mapping 0-based source_page and destination_page indexes").required(true))
                    .arg(boolean(
                        "replace-viewport",
                        "Replace differing destination view settings and report every difference",
                    )),
            ),
        );
    let stroke = group(
        "stroke",
        "Inspect, compile, render, and trace local v6 binary stroke (.rm) files",
    )
    .subcommand(
        Command::new("inspect")
            .about("Inspect structure, tools, and color palette of a .rm file")
            .arg(positional("file.rm", v::nonempty)),
    )
    .subcommand(
        Command::new("export")
            .about("Convert binary .rm file directly into a standalone layered SVG")
            .arg(positional("file.rm", v::nonempty))
            .arg(
                text(
                    "output",
                    "",
                    "Destination file for SVG (defaults to stdout)",
                )
                .short('o'),
            )
            .arg(
                text("width", "0", "Canvas width in points (default: 447.874)")
                    .value_parser(validated(numbers::float)),
            )
            .arg(
                text("height", "0", "Canvas height in points (default: 595.275)")
                    .value_parser(validated(numbers::float)),
            ),
    )
    .subcommand(
        Command::new("compile")
            .about("Compile a declarative InkScene JSON file into a v6 .rm file or patch one layer")
            .arg(positional("scene.json", v::nonempty))
            .arg(
                checked("output", v::nonempty, "Required destination path for compiled .rm file")
                    .short('o')
                    .required(true),
            )
            .arg(
                checked(
                    "layer",
                    v::layer_name,
                    "Compile only this named layer and patch it into --patch",
                )
                .requires("patch"),
            )
            .arg(
                checked(
                    "patch",
                    v::nonempty,
                    "Existing .rm file to patch with the compiled --layer",
                )
                .requires("layer"),
            ),
    )
    .subcommand(
        Command::new("render")
            .about("Render a local .rm file directly to a standalone PNG preview")
            .arg(positional("file.rm", v::nonempty))
            .arg(
                checked("output", v::nonempty, "Required destination path for PNG image")
                    .short('o')
                    .required(true),
            )
            .arg(
                Arg::new("profile")
                    .long("profile")
                    .allow_hyphen_values(true)
                    .default_value("remarkable2")
                    .value_parser(value_enum::<stroke::Profile>())
                    .help("Hardware canvas profile (remarkable2, paper-pro, paper-pro-move)"),
            )
            .arg(
                Arg::new("orientation")
                    .long("orientation")
                    .allow_hyphen_values(true)
                    .default_value("portrait")
                    .value_parser(value_enum::<stroke::Orientation>())
                    .help("Page orientation (portrait, landscape)"),
            )
            .arg(
                Arg::new("dpi")
                    .long("dpi")
                    .allow_hyphen_values(true)
                    .value_parser(validated(v::positive_dpi))
                    .help("Output DPI (defaults to the profile's native DPI)"),
            )
            .arg(
                Arg::new("background")
                    .long("background")
                    .allow_hyphen_values(true)
                    .default_value("paper")
                    .value_parser(value_enum::<stroke::Background>())
                    .help("Canvas background fill (paper, white, transparent)"),
            )
            .arg(boolean("grid", "Overlay coordinate grid and tick labels"))
            .arg(boolean("margins", "Overlay page safe-margin guides"))
            .arg(
                Arg::new("layer")
                    .long("layer")
                    .action(ArgAction::Append)
                    .allow_hyphen_values(true)
                    .value_parser(validated(v::layer_name))
                    .help("Render only the named layer (repeatable)"),
            )
            .arg(
                Arg::new("crop")
                    .long("crop")
                    .allow_hyphen_values(true)
                    .value_parser(validated(v::crop))
                    .help("Coordinate-space crop rectangle formatted as x,y,w,h"),
            ),
    )
    .subcommand(
        Command::new("swatch")
            .about("Generate a hardware calibration swatch .rm file")
            .arg(
                checked("output", v::nonempty, "Required destination path for swatch .rm file")
                    .short('o')
                    .required(true),
            )
            .arg(
                Arg::new("profile")
                    .long("profile")
                    .allow_hyphen_values(true)
                    .required(true)
                    .value_parser(value_enum::<stroke::Profile>())
                    .help("Required hardware canvas profile (remarkable2, paper-pro, paper-pro-move)"),
            )
            .arg(
                Arg::new("orientation")
                    .long("orientation")
                    .allow_hyphen_values(true)
                    .default_value("portrait")
                    .value_parser(value_enum::<stroke::Orientation>())
                    .help("Page orientation (portrait, landscape)"),
            ),
    )
    .subcommand(
        Command::new("trace")
            .about("Trace a PNG, JPEG, or WebP raster image into layered native .rm strokes")
            .arg(positional("image", v::nonempty))
            .arg(
                checked("output", v::nonempty, "Required destination path for traced .rm file")
                    .short('o')
                    .required(true),
            )
            .arg(
                Arg::new("preset")
                    .long("preset")
                    .allow_hyphen_values(true)
                    .default_value("pencil-sketch")
                    .value_parser(value_enum::<stroke::TracePreset>())
                    .help("Artistic decomposition preset (line-art, pencil-sketch, painterly, color-wash)"),
            )
            .arg(
                Arg::new("profile")
                    .long("profile")
                    .allow_hyphen_values(true)
                    .default_value("remarkable2")
                    .value_parser(value_enum::<stroke::Profile>())
                    .help("Hardware canvas profile (remarkable2, paper-pro, paper-pro-move)"),
            )
            .arg(
                Arg::new("orientation")
                    .long("orientation")
                    .allow_hyphen_values(true)
                    .default_value("portrait")
                    .value_parser(value_enum::<stroke::Orientation>())
                    .help("Page orientation (portrait, landscape)"),
            )
            .arg(
                Arg::new("fit")
                    .long("fit")
                    .allow_hyphen_values(true)
                    .default_value("contain")
                    .value_parser(value_enum::<stroke::FitMode>())
                    .help("Image framing mode within page margins (contain, cover)"),
            )
            .arg(
                Arg::new("max-strokes")
                    .long("max-strokes")
                    .allow_hyphen_values(true)
                    .value_parser(validated(v::positive_count))
                    .help("Override preset maximum stroke budget"),
            )
            .arg(
                Arg::new("max-points")
                    .long("max-points")
                    .allow_hyphen_values(true)
                    .value_parser(validated(v::positive_count))
                    .help("Override preset maximum point budget"),
            )
            .arg(
                Arg::new("seed")
                    .long("seed")
                    .allow_hyphen_values(true)
                    .value_parser(validated(v::seed))
                    .help("Override deterministic RNG seed"),
            ),
    );
    let skill = Command::new("skill")
        .about("Print the embedded SKILL.md usage guide for agents")
        .disable_help_subcommand(true)
        .subcommand(
            Command::new("install")
                .about("Install the agent skill in a target directory")
                .arg(
                    Arg::new("dir")
                        .value_name("dir")
                        .required(true)
                        .value_parser(clap::value_parser!(std::path::PathBuf))
                        .help("Parent directory for the installed skill"),
                ),
        )
        .subcommand(
            group(
                "reference",
                "Print the skill's per-command reference documents",
            )
            .subcommand(
                Command::new("list").about("List reference topics and the commands each documents"),
            )
            .subcommand(
                Command::new("cat")
                    .about("Print one embedded reference document verbatim")
                    .arg(Arg::new("topic").required(true).value_parser(UsageParser(
                        clap::builder::PossibleValuesParser::new(crate::skill::topics()),
                    ))),
            ),
        );
    let completion = group("completion", "Generate shell completion scripts").subcommands(
        ["bash", "zsh", "fish", "powershell"].map(|shell| {
            Command::new(shell)
                .about(format!("Generate {shell} completions"))
                .arg(boolean(
                    "no-descriptions",
                    "Omit descriptions from completions",
                ))
        }),
    );
    Command::new("remarkable")
        .about("High-performance, generic CLI gateway for reMarkable Cloud Sync v3")
        .version(env!("CARGO_PKG_VERSION"))
        .args_override_self(true)
        .disable_version_flag(true)
        .arg(
            Arg::new("version")
                .long("version")
                .short('v')
                .action(ArgAction::SetTrue)
                .help("Print the raw version string"),
        )
        .arg(
            text("config", "", "Path to rmapi credentials (otherwise REMARKABLE_CONFIG, existing $XDG_CONFIG_HOME/remarkable-cli/credentials with XDG base ~/.config, then ~/.rmapi)")
                .short('c')
                .global(true),
        )
        .arg(text("cache-dir", "", "Path to the cache of downloaded manifests, PDFs and strokes, safe to delete (defaults to ~/.cache/remarkable-cli)").global(true))
        .arg(boolean("debug", "Print outgoing reMarkable API requests for diagnostics").global(true))
        .arg(boolean("no-cache", "Disable local disk caching of blobs and manifests").global(true))
        .subcommands([
            auth,
            doc,
            stroke,
            skill,
            completion,
        ])
}
pub fn command(mode: Mode) -> Command {
    let options = HelpOptions {
        disable_completion: true,
        tree: cli_command_kit::TreeOptions {
            hide_generated_commands: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut root =
        cli_command_kit::setup(raw_command(), mode, &options).expect("valid command tree");
    fn alert(command: &mut Command) {
        let help = command.render_long_help().to_string();
        *command = command.clone().override_help(format!("{ALERT}\n{help}"));
        for child in command.get_subcommands_mut() {
            alert(child);
        }
    }
    if mode == Mode::Agent {
        alert(&mut root)
    }
    root
}
