//! File/folder icons for the remote list, ported from the Web
//! `playground/src/components/FileIcon.vue`: files use the rounded paper
//! silhouette with a folded corner and a white glyph, and folders use the
//! layered folder with an optional tag for special directories. Existing
//! filename/extension recognition and category folders are preserved.
//!
//! GPUI paints each SVG as a single tint, so every multi-colour Web shape is
//! split into static single-colour layers stacked in paint order. Alpha
//! overlays from the Web SVG are pre-blended into opaque tints at compile
//! time; no SVG markup is assembled while rendering.

use gpui_kit::component::Icon;
use gpui_kit::*;

use crate::sftp::EntryKind;

/// Mix `b` over `a` by `b_percent` (0..=100) for an opaque tint equivalent of
/// the Web SVG's translucent layers.
const fn mix(a: u32, b: u32, b_percent: u32) -> u32 {
    let a_percent = 100 - b_percent;
    let r = (((a >> 16) & 0xFF) * a_percent + ((b >> 16) & 0xFF) * b_percent + 50) / 100;
    let g = (((a >> 8) & 0xFF) * a_percent + ((b >> 8) & 0xFF) * b_percent + 50) / 100;
    let bl = ((a & 0xFF) * a_percent + (b & 0xFF) * b_percent + 50) / 100;
    (r << 16) | (g << 8) | bl
}

/// Web `FileIcon.vue` fold layer: white at 62% over the paper colour.
const fn fold_tint(color: u32) -> u32 {
    mix(color, 0xFFFFFF, 62)
}

/// Web `FileIcon.vue` folder shade layer: ink at 30% over the folder base.
const fn shadow_tint(base: u32, ink: u32) -> u32 {
    mix(base, ink, 30)
}

macro_rules! fill_svg {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="currentColor" d=""#,
            $d,
            r#""/></svg>"#
        )
    };
}

macro_rules! file_glyph_svg {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d=""#,
            $d,
            r#""/></svg>"#
        )
    };
}

/// Full-size 24-grid glyphs from `Icon.vue`/`ConnGlyph.vue`, scaled into the
/// Web paper so their effective stroke remains 1.4 px.
macro_rules! scaled_file_glyph_svg {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"><path transform="translate(6 7) scale(0.5)" d=""#,
            $d,
            r#""/></svg>"#
        )
    };
}

/// The Web folder tag is drawn at 0.52 scale around `(5.7, 8.2)` with a white
/// 2.7 stroke, producing the same ~1.4 px line as the Web component.
macro_rules! folder_tag_svg {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.7" stroke-linecap="round" stroke-linejoin="round"><path transform="translate(5.7 8.2) scale(0.52)" d=""#,
            $d,
            r#""/></svg>"#
        )
    };
}

const FOLDER_BACK_SVG: &str =
    fill_svg!("M1 5.2Q1 3.1 3 3.1H9L12 6H21Q23 6 23 8V18.2Q23 20.5 21 20.5H3Q1 20.5 1 18Z");
const FOLDER_CREAM_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="2.4" y="7" rx="1.4" width="19.2" height="11" fill="currentColor"/></svg>"#;
const FOLDER_BASE_SVG: &str =
    fill_svg!("M1 10Q1 8.4 2.8 8.4H21.2Q23 8.4 23 10V18.7Q23 20.6 21.1 20.6H2.9Q1 20.6 1 18.7Z");
const FOLDER_SHADOW_SVG: &str =
    fill_svg!("M1 13Q16 18 23 9V18.7Q23 20.6 21.1 20.6H2.9Q1 20.6 1 18.7Z");
const FILE_PAPER_SVG: &str = fill_svg!("M6 2h8l6 6v12q0 2-2 2H6q-2 0-2-2V4q0-2 2-2Z");
const FILE_FOLD_SVG: &str = fill_svg!("M14 2v5q0 1 1 1h5");

const GLYPH_TEXT: &str = file_glyph_svg!("M8 11h8m-8 3h8m-8 3h6");
const GLYPH_MD: &str = file_glyph_svg!("M7 17v-6l3 4 3-4v6m3-6v6l-1.5-2m1.5 2 1.5-2");
const GLYPH_JSON: &str = file_glyph_svg!(
    "M10 10Q8 10 9 13L7 14 9 15Q8 18 10 18M14 10Q16 10 15 13L17 14 15 15Q16 18 14 18"
);
const GLYPH_ARCHIVE: &str = file_glyph_svg!("M11 4h1M12 6h1m-2 2h1m0 2h1m-3 3h4v4h-4Z");
const GLYPH_SHELL: &str = file_glyph_svg!("M7 11l3 3-3 3m5 0h4");
const GLYPH_CODE: &str = file_glyph_svg!("m8 7-5 5 5 5m8-10 5 5-5 5m-3-13-3 16");
const GLYPH_IMAGE: &str = file_glyph_svg!("M8 11h8v8H8ZM9 17l2-2 1.5 1.5L14 15l2 2M14 12.2h.1");
const GLYPH_VIDEO: &str = file_glyph_svg!("M9 11v8l7-4Z");
const GLYPH_SHEET: &str = file_glyph_svg!("M8 11h8M8 15h8M12 11v8");

const GLYPH_LOCK: &str = scaled_file_glyph_svg!(
    "M7 10V7a5 5 0 0 1 10 0v3M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2ZM12 14v3"
);
const GLYPH_KEY: &str =
    scaled_file_glyph_svg!("M20.5 7.5a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM13 11 3 21m3-3 2 2m1-5 2 2");
const GLYPH_SHIELD: &str = scaled_file_glyph_svg!("M12 2 21 6v5q0 7-9 11-9-4-9-11V6ZM8 12l3 3 5-6");
const GLYPH_SETTINGS: &str = scaled_file_glyph_svg!(
    "M9.6 2h4.8l.6 2.5 2.1 1.3 2.5-.7 2.4 4.1-2 1.8v2l2 1.8-2.4 4.1-2.5-.7-2.1 1.3-.6 2.5H9.6L9 19.5l-2.1-1.3-2.5.7L2 14.8 4 13v-2L2 9.2l2.4-4.1 2.5.7L9 4.5ZM15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0"
);
const GLYPH_FILE: &str = scaled_file_glyph_svg!("M5 3h9l5 5v13H5ZM13 3v6h6M9 13h6M9 17h4");
const GLYPH_PLAY: &str = scaled_file_glyph_svg!("M6 4v16l14-8Z");

const TAG_DOWN: &str = folder_tag_svg!("M12 4v16m-7-7 7 7 7-7");
const TAG_LIST: &str = folder_tag_svg!("M9 5h12M9 12h12M9 19h12M3 5h.8M3 12h.8M3 19h.8");
const TAG_PHOTO: &str = folder_tag_svg!("M3 5h18v14H3ZM3 17l6-6 3.5 3.5 3-3 5.5 5.5M16 8h.1");
const TAG_VIDEO: &str = folder_tag_svg!("M9 11v8l7-4Z");
const TAG_HOME: &str = folder_tag_svg!("M3 10l9-7 9 7v9a2 2 0 0 1-2 2h-5v-8h-4v8H5a2 2 0 0 1-2-2Z");
const TAG_SIDE: &str = folder_tag_svg!(
    "M4 3.5H20Q22 3.5 22 5.5V18.5Q22 20.5 20 20.5H4Q2 20.5 2 18.5V5.5Q2 3.5 4 3.5ZM9 4V20"
);
const TAG_CLOUD: &str = folder_tag_svg!(
    "M7 18h-1a4.5 4.5 0 1 1 .3-9 6 6 0 0 1 11.5 1 4 4 0 0 1 .2 8h-1m-5 3v-9m-3 3 3-3 3 3"
);
const TAG_REFRESH: &str = folder_tag_svg!("M20.5 9a9 9 0 1 0-.6 7M21 3v6h-6");
const TAG_TRASH: &str =
    folder_tag_svg!("M3 6h18M9 6V3h6v3M6 6l1 14q0 1 1 1h8q1 0 1-1l1-14M10 10v7m4-7v7");
const TAG_PLAY: &str = folder_tag_svg!("M6 4v16l14-8Z");
const TAG_CODE: &str = folder_tag_svg!("m8 7-5 5 5 5m8-10 5 5-5 5m-3-13-3 16");
const TAG_CHECK: &str = folder_tag_svg!("m4 12 5 5L20 6");
const TAG_SETTINGS: &str = folder_tag_svg!(
    "M9.6 2h4.8l.6 2.5 2.1 1.3 2.5-.7 2.4 4.1-2 1.8v2l2 1.8-2.4 4.1-2.5-.7-2.1 1.3-.6 2.5H9.6L9 19.5l-2.1-1.3-2.5.7L2 14.8 4 13v-2L2 9.2l2.4-4.1 2.5.7L9 4.5ZM15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0"
);
const TAG_TERMINAL: &str =
    folder_tag_svg!("M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4ZM6 9l3 3-3 3m6 0h5");
const TAG_UPLOAD: &str =
    folder_tag_svg!("M4 15v4q0 2 2 2h12q2 0 2-2v-4M12 15V3M6.5 8.5 12 3l5.5 5.5");
const TAG_ARCHIVE: &str = folder_tag_svg!("M11 4h1M12 6h1m-2 2h1m0 2h1m-3 3h4v4h-4Z");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileLook {
    color: u32,
    glyph: &'static str,
}

const fn file_look(color: u32, glyph: &'static str) -> FileLook {
    FileLook { color, glyph }
}

const DEFAULT_FILE_LOOK: FileLook = file_look(0x7494AC, GLYPH_TEXT);

fn file_look_for(icon_name: &str) -> FileLook {
    match icon_name {
        "rust" => file_look(0xE17B3C, GLYPH_TEXT),
        "lock" => file_look(0x7091B4, GLYPH_LOCK),
        "markdown" | "readme" | "changelog" => file_look(0x477CE0, GLYPH_MD),
        "license" => file_look(0xD08B1C, GLYPH_TEXT),
        "json" | "npm" => file_look(0xD08B1C, GLYPH_JSON),
        "toml" | "yaml" | "xml" => file_look(0x4F7CD6, GLYPH_CODE),
        "settings" => file_look(0x7091B4, GLYPH_SETTINGS),
        "log" => file_look(0x7091B4, GLYPH_TEXT),
        "git" | "makefile" => file_look(0xE17B3C, GLYPH_CODE),
        "docker" | "cpp" | "exe" => file_look(0x4B6B8A, GLYPH_CODE),
        "console" | "powershell" => file_look(0x278B76, GLYPH_SHELL),
        "python" | "typescript" | "javascript" | "react_ts" | "vue" | "html" | "css" => {
            file_look(0x4F7CD6, GLYPH_CODE)
        }
        "go" => file_look(0x2F9D80, GLYPH_CODE),
        "java" | "pdf" => file_look(0xD24A4A, GLYPH_TEXT),
        "csharp" => file_look(0x9067D8, GLYPH_CODE),
        "php" => file_look(0x8261DF, GLYPH_CODE),
        "image" | "svg" => file_look(0x2F9D80, GLYPH_IMAGE),
        "zip" => file_look(0x9067D8, GLYPH_ARCHIVE),
        "document" => file_look(0x7091B4, GLYPH_TEXT),
        "word" => file_look(0x4B6B8A, GLYPH_FILE),
        "table" => file_look(0x1F9D6B, GLYPH_SHEET),
        "powerpoint" => file_look(0xE17B3C, GLYPH_PLAY),
        "database" => file_look(0x4B6B8A, GLYPH_ARCHIVE),
        "key" => file_look(0x2F9D80, GLYPH_KEY),
        "certificate" => file_look(0xD08B1C, GLYPH_SHIELD),
        "font" => file_look(0x9067D8, GLYPH_TEXT),
        "video" => file_look(0xB0569B, GLYPH_VIDEO),
        "audio" => file_look(0xD24A4A, GLYPH_PLAY),
        _ => DEFAULT_FILE_LOOK,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FolderLook {
    ink: u32,
    base: u32,
    tag: Option<&'static str>,
}

const FOLDER_YELLOW: FolderLook = FolderLook {
    ink: 0xE9A40B,
    base: 0xFFCC4C,
    tag: None,
};
const FOLDER_DOWNLOAD: FolderLook = FolderLook {
    ink: 0x169C78,
    base: 0x43C5A3,
    tag: Some(TAG_DOWN),
};
const FOLDER_DOCS: FolderLook = FolderLook {
    ink: 0x347CDF,
    base: 0x60A6F7,
    tag: Some(TAG_LIST),
};
const FOLDER_IMAGES: FolderLook = FolderLook {
    ink: 0x8261DF,
    base: 0xA88AF5,
    tag: Some(TAG_PHOTO),
};
const FOLDER_DESKTOP: FolderLook = FolderLook {
    ink: 0x4F5FD0,
    base: 0x8291ED,
    tag: Some(TAG_SIDE),
};
const FOLDER_VIDEO: FolderLook = FolderLook {
    ink: 0xB0569B,
    base: 0xD58BC4,
    tag: Some(TAG_VIDEO),
};
const FOLDER_AUDIO: FolderLook = FolderLook {
    ink: 0xD0782C,
    base: 0xF2A65A,
    tag: Some(TAG_PLAY),
};
const FOLDER_SRC: FolderLook = FolderLook {
    ink: 0x347CDF,
    base: 0x60A6F7,
    tag: Some(TAG_CODE),
};
const FOLDER_TEST: FolderLook = FolderLook {
    ink: 0x169C78,
    base: 0x43C5A3,
    tag: Some(TAG_CHECK),
};
const FOLDER_CONFIG: FolderLook = FolderLook {
    ink: 0x4B6B8A,
    base: 0x86A6C4,
    tag: Some(TAG_SETTINGS),
};
const FOLDER_GIT: FolderLook = FolderLook {
    ink: 0xD0782C,
    base: 0xF2A65A,
    tag: Some(TAG_CODE),
};
const FOLDER_GITHUB: FolderLook = FolderLook {
    ink: 0x4F5FD0,
    base: 0x8291ED,
    tag: Some(TAG_CODE),
};
const FOLDER_NODE: FolderLook = FolderLook {
    ink: 0x169C78,
    base: 0x43C5A3,
    tag: Some(TAG_CODE),
};
const FOLDER_SCRIPTS: FolderLook = FolderLook {
    ink: 0x1F8A8A,
    base: 0x56C4C4,
    tag: Some(TAG_TERMINAL),
};
const FOLDER_DIST: FolderLook = FolderLook {
    ink: 0xD0782C,
    base: 0xF2A65A,
    tag: Some(TAG_UPLOAD),
};
const FOLDER_HOME: FolderLook = FolderLook {
    ink: 0x1F8A8A,
    base: 0x56C4C4,
    tag: Some(TAG_HOME),
};
const FOLDER_PUBLIC: FolderLook = FolderLook {
    ink: 0x4B6B8A,
    base: 0x86A6C4,
    tag: Some(TAG_CLOUD),
};
const FOLDER_PACKAGES: FolderLook = FolderLook {
    ink: 0xD0782C,
    base: 0xF2A65A,
    tag: Some(TAG_ARCHIVE),
};
const FOLDER_TEMP: FolderLook = FolderLook {
    ink: 0x4B6B8A,
    base: 0x86A6C4,
    tag: Some(TAG_REFRESH),
};
const FOLDER_TRASH: FolderLook = FolderLook {
    ink: 0xC0392B,
    base: 0xE58076,
    tag: Some(TAG_TRASH),
};

fn folder_look_for(icon_name: Option<&str>) -> FolderLook {
    match icon_name {
        Some("folder-src") => FOLDER_SRC,
        Some("folder-test") => FOLDER_TEST,
        Some("folder-docs") => FOLDER_DOCS,
        Some("folder-config") => FOLDER_CONFIG,
        Some("folder-git") => FOLDER_GIT,
        Some("folder-github") => FOLDER_GITHUB,
        Some("folder-node") => FOLDER_NODE,
        Some("folder-scripts") => FOLDER_SCRIPTS,
        Some("folder-images") => FOLDER_IMAGES,
        Some("folder-dist") => FOLDER_DIST,
        Some("folder-download") => FOLDER_DOWNLOAD,
        Some("folder-home") => FOLDER_HOME,
        Some("folder-desktop") => FOLDER_DESKTOP,
        Some("folder-public") => FOLDER_PUBLIC,
        Some("folder-packages") => FOLDER_PACKAGES,
        Some("folder-temp") => FOLDER_TEMP,
        Some("folder-trash") => FOLDER_TRASH,
        Some("folder-video") => FOLDER_VIDEO,
        Some("folder-audio") => FOLDER_AUDIO,
        _ => FOLDER_YELLOW,
    }
}

/// Folder category key for recognizable folder names; `None` means the folder
/// uses the default Web yellow folder.
pub(crate) fn folder_icon_name(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        ".git" => "folder-git",
        ".github" => "folder-github",
        "src" | "source" => "folder-src",
        "test" | "tests" | "__tests__" => "folder-test",
        "doc" | "docs" | "document" | "documents" | "文档" => "folder-docs",
        "config" | "configs" | ".config" => "folder-config",
        "node_modules" => "folder-node",
        "script" | "scripts" => "folder-scripts",
        "image" | "images" | "img" | "assets" | "picture" | "pictures" | "图片" => {
            "folder-images"
        }
        "dist" | "build" | "out" | "target" => "folder-dist",
        "download" | "downloads" | "下载" => "folder-download",
        "home" => "folder-home",
        "desktop" | "桌面" => "folder-desktop",
        "video" | "videos" | "movie" | "movies" | "视频" => "folder-video",
        "music" | "audio" | "audios" | "音乐" => "folder-audio",
        "public" | "static" => "folder-public",
        "package" | "packages" => "folder-packages",
        "temp" | "tmp" => "folder-temp",
        "trash" | ".trash" => "folder-trash",
        _ => return None,
    })
}

/// File icon name matched by exact filename first, then extension.
pub(crate) fn file_icon_name(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env.") {
        return "settings";
    }
    if matches!(lower.as_str(), "id_rsa" | "id_ed25519" | "id_ecdsa") {
        return "key";
    }
    match lower.as_str() {
        "cargo.toml" => return "rust",
        "cargo.lock" => return "lock",
        "readme" | "readme.md" | "readme.rst" | "readme.txt" => return "readme",
        "changelog" | "changelog.md" | "changelog.txt" => return "changelog",
        "license" | "license.md" | "license.txt" | "licence" | "copying" => return "license",
        "dockerfile"
        | "containerfile"
        | "docker-compose.yml"
        | "docker-compose.yaml"
        | "compose.yml"
        | "compose.yaml"
        | ".dockerignore" => return "docker",
        "makefile" | "gnumakefile" => return "makefile",
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".git" => return "git",
        "package.json" | "package-lock.json" | ".npmrc" => return "npm",
        _ => {}
    }
    let ext = lower.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    match ext {
        "rs" => "rust",
        "toml" => "toml",
        "lock" => "lock",
        "md" | "markdown" | "mdx" => "markdown",
        "json" | "jsonc" => "json",
        "yaml" | "yml" => "yaml",
        "ini" | "conf" | "config" | "cfg" | "properties" | "env" => "settings",
        "sh" | "bash" | "zsh" => "console",
        "ps1" | "psm1" | "psd1" => "powershell",
        "py" | "pyw" => "python",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "react_ts",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "vue" => "vue",
        "html" | "htm" => "html",
        "css" => "css",
        "go" => "go",
        "java" => "java",
        "c" | "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" => "cpp",
        "cs" => "csharp",
        "php" => "php",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" => "image",
        "svg" => "svg",
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" => "zip",
        "txt" | "text" => "document",
        "pdf" => "pdf",
        "doc" | "docx" | "rtf" | "odt" => "word",
        "xls" | "xlsx" | "xlsm" | "csv" | "tsv" | "ods" => "table",
        "ppt" | "pptx" | "pptm" | "odp" => "powerpoint",
        "db" | "sqlite" | "sqlite3" | "sql" => "database",
        "key" | "ppk" | "pem" => "key",
        "crt" | "cer" | "cert" => "certificate",
        "ttf" | "otf" | "woff" | "woff2" | "eot" => "font",
        "xml" | "plist" | "xaml" => "xml",
        "exe" | "dll" | "msi" | "bat" | "cmd" | "com" => "exe",
        "log" => "log",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "flv" | "m4v" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => "audio",
        _ => "document",
    }
}

/// Short Chinese type description shown in the 类型 column for a file.
pub(crate) fn file_type_label(name: &str) -> &'static str {
    match file_icon_name(name) {
        "rust" => "Rust 文件",
        "lock" => "锁文件",
        "markdown" | "readme" | "changelog" => "Markdown",
        "license" => "许可证",
        "json" => "JSON 文件",
        "toml" => "TOML 文件",
        "yaml" => "YAML 配置",
        "settings" => "配置文件",
        "git" => "Git 配置",
        "docker" => "Dockerfile",
        "console" => "Shell 脚本",
        "powershell" => "PowerShell",
        "python" => "Python 文件",
        "typescript" => "TS 源文件",
        "react_ts" => "React TSX",
        "javascript" => "JS 脚本",
        "vue" => "Vue 组件",
        "html" => "HTML 文件",
        "css" => "CSS 样式",
        "go" => "Go 文件",
        "java" => "Java 文件",
        "cpp" => "C/C++ 文件",
        "csharp" => "C# 文件",
        "php" => "PHP 文件",
        "image" => "图片",
        "svg" => "SVG 图片",
        "zip" => "压缩包",
        "document" => "文本文件",
        "pdf" => "PDF 文档",
        "word" => "Word 文档",
        "table" => "表格",
        "powerpoint" => "PPT 演示",
        "database" => "数据库",
        "key" => "密钥",
        "certificate" => "证书",
        "font" => "字体",
        "xml" => "XML 文件",
        "exe" => "可执行文件",
        "log" => "日志文件",
        "makefile" => "Makefile",
        "npm" => "npm 配置",
        "video" => "视频",
        "audio" => "音频",
        _ => "文件",
    }
}

/// Short type description for an entry in the remote list.
pub(crate) fn entry_type_label(kind: EntryKind, name: &str) -> &'static str {
    match kind {
        EntryKind::Directory => "文件夹",
        EntryKind::File => file_type_label(name),
        EntryKind::Symlink => "符号链接",
        EntryKind::Other => "其他",
    }
}

fn icon_layer(svg: &'static str, color: u32, size: f32) -> Icon {
    Icon::default()
        .data(svg.as_bytes())
        .size(px(size))
        .text_color(rgb(color))
}

/// Stacks static single-colour SVG layers in paint order.
fn layered_icon(layers: &[(&'static str, u32)], size: f32) -> Div {
    let mut stack = div().relative().w(px(size)).h(px(size)).flex_shrink_0();
    for (index, &(svg, color)) in layers.iter().enumerate() {
        let element = icon_layer(svg, color, size);
        if index == 0 {
            stack = stack.child(element);
        } else {
            stack = stack.child(div().absolute().top_0().left_0().child(element));
        }
    }
    stack
}

fn file_icon(icon_name: &str, size: f32) -> Div {
    let look = file_look_for(icon_name);
    layered_icon(
        &[
            (FILE_PAPER_SVG, look.color),
            (FILE_FOLD_SVG, fold_tint(look.color)),
            (look.glyph, 0xFFFFFF),
        ],
        size,
    )
}

fn folder_icon(icon_name: Option<&str>, size: f32) -> Div {
    let look = folder_look_for(icon_name);
    let shadow = shadow_tint(look.base, look.ink);
    let layers = [
        (FOLDER_BACK_SVG, look.ink),
        (FOLDER_CREAM_SVG, 0xFFF6D9),
        (FOLDER_BASE_SVG, look.base),
        (FOLDER_SHADOW_SVG, shadow),
        (look.tag.unwrap_or(FOLDER_BASE_SVG), 0xFFFFFF),
    ];
    let len = if look.tag.is_some() { 5 } else { 4 };
    layered_icon(&layers[..len], size)
}

/// Renders the Web-styled file/folder icon for a remote entry.
pub(crate) fn entry_icon(kind: EntryKind, name: &str, size: f32) -> Div {
    match kind {
        EntryKind::Directory => folder_icon(folder_icon_name(name), size),
        EntryKind::File | EntryKind::Symlink | EntryKind::Other => {
            file_icon(file_icon_name(name), size)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_FILE_LOOK, FILE_FOLD_SVG, FILE_PAPER_SVG, FOLDER_AUDIO, FOLDER_BACK_SVG,
        FOLDER_BASE_SVG, FOLDER_CREAM_SVG, FOLDER_DESKTOP, FOLDER_DOCS, FOLDER_DOWNLOAD,
        FOLDER_IMAGES, FOLDER_SHADOW_SVG, FOLDER_VIDEO, FOLDER_YELLOW, FileLook, FolderLook,
        GLYPH_ARCHIVE, GLYPH_CODE, GLYPH_IMAGE, GLYPH_JSON, GLYPH_MD, GLYPH_SHEET, GLYPH_SHELL,
        GLYPH_TEXT, GLYPH_VIDEO, TAG_DOWN, TAG_LIST, TAG_PHOTO, entry_icon, file_icon_name,
        file_look_for, folder_icon_name, folder_look_for,
    };
    use crate::sftp::EntryKind;

    fn folder_names() -> [&'static str; 19] {
        [
            "folder-src",
            "folder-test",
            "folder-docs",
            "folder-config",
            "folder-git",
            "folder-github",
            "folder-node",
            "folder-scripts",
            "folder-images",
            "folder-dist",
            "folder-download",
            "folder-home",
            "folder-desktop",
            "folder-public",
            "folder-packages",
            "folder-temp",
            "folder-trash",
            "folder-video",
            "folder-audio",
        ]
    }

    #[test]
    fn folder_names_map_to_category_icons_with_yellow_fallback() {
        assert_eq!(folder_icon_name("src"), Some("folder-src"));
        assert_eq!(folder_icon_name(".git"), Some("folder-git"));
        assert_eq!(folder_icon_name(".github"), Some("folder-github"));
        assert_eq!(folder_icon_name("node_modules"), Some("folder-node"));
        assert_eq!(folder_icon_name("Docs"), Some("folder-docs"));
        assert_eq!(folder_icon_name("Documents"), Some("folder-docs"));
        assert_eq!(folder_icon_name("文档"), Some("folder-docs"));
        assert_eq!(folder_icon_name("Desktop"), Some("folder-desktop"));
        assert_eq!(folder_icon_name("桌面"), Some("folder-desktop"));
        assert_eq!(folder_icon_name("Downloads"), Some("folder-download"));
        assert_eq!(folder_icon_name("下载"), Some("folder-download"));
        assert_eq!(folder_icon_name("Pictures"), Some("folder-images"));
        assert_eq!(folder_icon_name("图片"), Some("folder-images"));
        assert_eq!(folder_icon_name("Videos"), Some("folder-video"));
        assert_eq!(folder_icon_name("视频"), Some("folder-video"));
        assert_eq!(folder_icon_name("Music"), Some("folder-audio"));
        assert_eq!(folder_icon_name("音乐"), Some("folder-audio"));
        assert_eq!(folder_icon_name("data"), None);
        assert_eq!(folder_icon_name("old_config"), None);
        assert_eq!(folder_look_for(None), FOLDER_YELLOW);
        assert_eq!(folder_look_for(Some("unknown")), FOLDER_YELLOW);
    }

    #[test]
    fn file_names_and_extensions_stay_recognized() {
        assert_eq!(file_icon_name("main.rs"), "rust");
        assert_eq!(file_icon_name("Cargo.toml"), "rust");
        assert_eq!(file_icon_name("Cargo.lock"), "lock");
        assert_eq!(file_icon_name("README.md"), "readme");
        assert_eq!(file_icon_name("CHANGELOG.md"), "changelog");
        assert_eq!(file_icon_name("LICENSE"), "license");
        assert_eq!(file_icon_name("config.json"), "json");
        assert_eq!(file_icon_name("deploy.YAML"), "yaml");
        assert_eq!(file_icon_name(".env"), "settings");
        assert_eq!(file_icon_name("Dockerfile"), "docker");
        assert_eq!(file_icon_name("build.sh"), "console");
        assert_eq!(file_icon_name("App.tsx"), "react_ts");
        assert_eq!(file_icon_name("photo.png"), "image");
        assert_eq!(file_icon_name("backup.tar.gz"), "zip");
        assert_eq!(file_icon_name("id_rsa"), "key");
        assert_eq!(file_icon_name("server.crt"), "certificate");
        assert_eq!(file_icon_name("package-lock.json"), "npm");
        assert_eq!(file_icon_name("unknown.zzz"), "document");
        assert_eq!(file_icon_name("Makefile"), "makefile");
    }

    #[test]
    fn web_file_looks_preserve_every_recognized_type() {
        assert_eq!(
            file_look_for("rust"),
            FileLook {
                color: 0xE17B3C,
                glyph: GLYPH_TEXT
            }
        );
        assert_eq!(
            file_look_for("markdown"),
            FileLook {
                color: 0x477CE0,
                glyph: GLYPH_MD
            }
        );
        assert_eq!(
            file_look_for("json"),
            FileLook {
                color: 0xD08B1C,
                glyph: GLYPH_JSON
            }
        );
        assert_eq!(
            file_look_for("zip"),
            FileLook {
                color: 0x9067D8,
                glyph: GLYPH_ARCHIVE
            }
        );
        assert_eq!(
            file_look_for("console"),
            FileLook {
                color: 0x278B76,
                glyph: GLYPH_SHELL
            }
        );
        assert_eq!(
            file_look_for("python"),
            FileLook {
                color: 0x4F7CD6,
                glyph: GLYPH_CODE
            }
        );
        assert_eq!(
            file_look_for("image"),
            FileLook {
                color: 0x2F9D80,
                glyph: GLYPH_IMAGE
            }
        );
        assert_eq!(
            file_look_for("video"),
            FileLook {
                color: 0xB0569B,
                glyph: GLYPH_VIDEO
            }
        );
        assert_eq!(
            file_look_for("table"),
            FileLook {
                color: 0x1F9D6B,
                glyph: GLYPH_SHEET
            }
        );
        assert_eq!(
            file_look_for("exe"),
            FileLook {
                color: 0x4B6B8A,
                glyph: GLYPH_CODE
            }
        );
        assert_eq!(file_look_for("unknown"), DEFAULT_FILE_LOOK);
        assert_eq!(DEFAULT_FILE_LOOK.color, 0x7494AC);

        let examples = [
            "main.rs",
            "Cargo.toml",
            "Cargo.lock",
            "README.md",
            "CHANGELOG.md",
            "LICENSE",
            "config.json",
            "app.toml",
            "deploy.yaml",
            ".env",
            ".gitignore",
            "Dockerfile",
            "build.sh",
            "run.ps1",
            "main.py",
            "app.ts",
            "App.tsx",
            "index.js",
            "App.vue",
            "index.html",
            "style.css",
            "main.go",
            "Main.java",
            "main.cpp",
            "Program.cs",
            "index.php",
            "photo.png",
            "logo.svg",
            "archive.zip",
            "notes.txt",
            "report.pdf",
            "doc.docx",
            "sheet.xlsx",
            "slides.pptx",
            "app.db",
            "id_rsa",
            "server.crt",
            "font.woff2",
            "config.xml",
            "app.exe",
            "app.log",
            "Makefile",
            "package-lock.json",
            "demo.mp4",
            "music.mp3",
            "unknown.zzz",
        ];
        for example in examples {
            let look = file_look_for(file_icon_name(example));
            assert_ne!(look.color, 0);
            assert!(look.glyph.contains("<svg"), "{example}");
            assert!(
                look.glyph.contains("stroke-linejoin=\"round\""),
                "{example} -> {look:?}"
            );
        }
    }

    #[test]
    fn web_file_paper_fold_and_glyph_layers_match_file_icon_vue() {
        assert!(FILE_PAPER_SVG.contains("M6 2h8l6 6v12q0 2-2 2H6q-2 0-2-2V4q0-2 2-2Z"));
        assert!(FILE_FOLD_SVG.contains("M14 2v5q0 1 1 1h5"));
        assert!(GLYPH_TEXT.contains("M8 11h8m-8 3h8m-8 3h6"));
        assert!(GLYPH_MD.contains("M7 17v-6l3 4 3-4v6m3-6v6l-1.5-2m1.5 2 1.5-2"));
        assert!(GLYPH_JSON.contains(
            "M10 10Q8 10 9 13L7 14 9 15Q8 18 10 18M14 10Q16 10 15 13L17 14 15 15Q16 18 14 18"
        ));
        assert!(GLYPH_ARCHIVE.contains("M11 4h1M12 6h1m-2 2h1m0 2h1m-3 3h4v4h-4Z"));
        assert!(GLYPH_IMAGE.contains("M8 11h8v8H8ZM9 17l2-2 1.5 1.5L14 15l2 2M14 12.2h.1"));
        assert!(GLYPH_VIDEO.contains("M9 11v8l7-4Z"));
        assert!(GLYPH_SHEET.contains("M8 11h8M8 15h8M12 11v8"));
        assert!(GLYPH_TEXT.contains("stroke-width=\"1.4\""));
        assert!(GLYPH_MD.contains("stroke-linecap=\"round\""));
    }

    #[test]
    fn web_folder_layers_and_special_directories_follow_file_icon_vue() {
        assert!(FOLDER_BACK_SVG.contains(
            "M1 5.2Q1 3.1 3 3.1H9L12 6H21Q23 6 23 8V18.2Q23 20.5 21 20.5H3Q1 20.5 1 18Z"
        ));
        assert!(FOLDER_CREAM_SVG.contains("x=\"2.4\" y=\"7\" rx=\"1.4\""));
        assert!(FOLDER_BASE_SVG.contains(
            "M1 10Q1 8.4 2.8 8.4H21.2Q23 8.4 23 10V18.7Q23 20.6 21.1 20.6H2.9Q1 20.6 1 18.7Z"
        ));
        assert!(
            FOLDER_SHADOW_SVG
                .contains("M1 13Q16 18 23 9V18.7Q23 20.6 21.1 20.6H2.9Q1 20.6 1 18.7Z")
        );

        assert_eq!(
            FOLDER_YELLOW,
            FolderLook {
                ink: 0xE9A40B,
                base: 0xFFCC4C,
                tag: None
            }
        );
        assert_eq!(
            FOLDER_DOWNLOAD,
            FolderLook {
                ink: 0x169C78,
                base: 0x43C5A3,
                tag: Some(TAG_DOWN)
            }
        );
        assert_eq!(
            FOLDER_DOCS,
            FolderLook {
                ink: 0x347CDF,
                base: 0x60A6F7,
                tag: Some(TAG_LIST)
            }
        );
        assert_eq!(
            FOLDER_IMAGES,
            FolderLook {
                ink: 0x8261DF,
                base: 0xA88AF5,
                tag: Some(TAG_PHOTO)
            }
        );
        assert_ne!(FOLDER_DESKTOP, FOLDER_YELLOW);
        assert_ne!(FOLDER_VIDEO, FOLDER_YELLOW);
        assert_ne!(FOLDER_AUDIO, FOLDER_YELLOW);
        assert!(TAG_DOWN.contains("M12 4v16m-7-7 7 7 7-7"));
        assert!(TAG_LIST.contains("M9 5h12M9 12h12M9 19h12M3 5h.8M3 12h.8M3 19h.8"));
        assert!(TAG_PHOTO.contains("M3 5h18v14H3ZM3 17l6-6 3.5 3.5 3-3 5.5 5.5M16 8h.1"));
        assert!(TAG_DOWN.contains("scale(0.52)"));
        assert!(TAG_DOWN.contains("stroke-width=\"2.7\""));

        for mapped in folder_names() {
            let look = folder_look_for(Some(mapped));
            assert_ne!(look, FOLDER_YELLOW, "{mapped} must stay recognizable");
            assert!(look.tag.is_some(), "{mapped} must keep its category tag");
        }
        for (kind, name) in [
            (EntryKind::Directory, "下载"),
            (EntryKind::Directory, "文档"),
            (EntryKind::Directory, "图片"),
            (EntryKind::Directory, "未知目录"),
            (EntryKind::File, "main.rs"),
            (EntryKind::Symlink, "README.md"),
            (EntryKind::Other, "notes.txt"),
        ] {
            let _ = entry_icon(kind, name, 16.);
        }
    }
}

#[cfg(test)]
mod type_label_tests {
    use super::{entry_type_label, file_type_label};
    use crate::sftp::EntryKind;

    #[test]
    fn file_types_get_short_chinese_descriptions() {
        assert_eq!(file_type_label("main.rs"), "Rust 文件");
        assert_eq!(file_type_label("Cargo.lock"), "锁文件");
        assert_eq!(file_type_label("README.md"), "Markdown");
        assert_eq!(file_type_label("config.json"), "JSON 文件");
        assert_eq!(file_type_label("deploy.yaml"), "YAML 配置");
        assert_eq!(file_type_label(".env"), "配置文件");
        assert_eq!(file_type_label("Dockerfile"), "Dockerfile");
        assert_eq!(file_type_label("build.sh"), "Shell 脚本");
        assert_eq!(file_type_label("App.tsx"), "React TSX");
        assert_eq!(file_type_label("photo.png"), "图片");
        assert_eq!(file_type_label("backup.tar.gz"), "压缩包");
        assert_eq!(file_type_label("report.pdf"), "PDF 文档");
        assert_eq!(file_type_label("unknown.zzz"), "文本文件");
    }

    #[test]
    fn entry_type_labels_cover_folders_and_symlinks() {
        assert_eq!(entry_type_label(EntryKind::Directory, "src"), "文件夹");
        assert_eq!(entry_type_label(EntryKind::File, "main.rs"), "Rust 文件");
        assert_eq!(entry_type_label(EntryKind::Symlink, "link"), "符号链接");
        assert_eq!(entry_type_label(EntryKind::Other, "socket"), "其他");
    }
}
