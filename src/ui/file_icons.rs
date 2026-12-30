//! File/folder icon mapping for the remote list: files use the selected
//! Material Icon Theme set (MIT); all directories use the traditional yellow
//! open-folder icon from Microsoft Fluent Emoji (MIT).
//!
//! GPUI renders an SVG as a single-tinted alpha mask, so the generated
//! `assets::material_icons` data splits each flat-colour Material icon by
//! paint-order colour runs into one `currentColor` layer per colour. Stacking
//! those layers restores the original multi-colour appearance without a PNG
//! decoder.

use gpui_kit::component::Icon;
use gpui_kit::*;

use crate::assets::material_icons;
use crate::sftp::EntryKind;

/// Material folder icon for recognizable folder categories; `None` means the
/// folder uses the traditional yellow open-folder icon.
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

/// Renders a Material icon as stacked single-tint layers matching the source
/// SVG's original colours and paint order.
pub(crate) fn material_icon(name: &str, size: f32) -> Div {
    let icon = material_icons::lookup(name)
        .or_else(|| material_icons::lookup("document"))
        .expect("document fallback icon exists");
    let mut stack = div().relative().w(px(size)).h(px(size)).flex_shrink_0();
    for (index, layer) in icon.layers.iter().enumerate() {
        let element = Icon::default()
            .data(layer.svg.as_bytes())
            .size(px(size))
            .text_color(rgb(layer.color));
        if index == 0 {
            stack = stack.child(element);
        } else {
            stack = stack.child(div().absolute().top_0().left_0().child(element));
        }
    }
    stack
}

const CLASSIC_FOLDER_BACK_SVG: &str = include_str!("../icons/classic-folder-back.svg");
const CLASSIC_FOLDER_FRONT_SVG: &str = include_str!("../icons/classic-folder-front.svg");

/// Renders the traditional yellow open-folder icon used for all directories.
pub(crate) fn classic_folder_icon(size: f32) -> Div {
    let back = Icon::default()
        .data(CLASSIC_FOLDER_BACK_SVG.as_bytes())
        .size(px(size))
        .text_color(rgb(0xFFB02E));
    let front = Icon::default()
        .data(CLASSIC_FOLDER_FRONT_SVG.as_bytes())
        .size(px(size))
        .text_color(rgb(0xFCD53F));
    div()
        .relative()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .child(back)
        .child(div().absolute().top_0().left_0().child(front))
}

/// Renders the file/folder icon for a remote entry.
pub(crate) fn entry_icon(kind: EntryKind, name: &str, size: f32) -> Div {
    match kind {
        EntryKind::Directory => match folder_icon_name(name) {
            Some(icon) => material_icon(icon, size),
            None => classic_folder_icon(size),
        },
        EntryKind::File | EntryKind::Symlink | EntryKind::Other => {
            material_icon(file_icon_name(name), size)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{file_icon_name, folder_icon_name};
    use crate::assets::material_icons;

    #[test]
    fn folder_names_map_to_category_icons_with_classic_fallback() {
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
        let source = include_str!("../icons/classic-folder-back.svg");
        assert!(source.contains("fill=\"currentColor\""));
        let front = include_str!("../icons/classic-folder-front.svg");
        assert!(front.contains("fill=\"currentColor\""));
    }

    #[test]
    fn file_names_and_extensions_map_to_material_file_icons() {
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
    fn all_mapped_icons_exist_in_generated_data() {
        for folder in [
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
        ] {
            assert!(material_icons::lookup(folder).is_some(), "{folder}");
        }
        for example in [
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
        ] {
            let name = file_icon_name(example);
            assert!(
                material_icons::lookup(name).is_some(),
                "{example} -> {name}"
            );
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
