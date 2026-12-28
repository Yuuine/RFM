//! What's-new highlights tab: shown once after an update (or opened from
//! Settings → 关于与更新).
#![allow(clippy::collapsible_if)]

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::ui::font_scale::font_px;

/// Full release history (GitHub Releases list) linked from the page footer.
const FULL_CHANGELOG_URL: &str = "https://github.com/Yuuine/RFM/releases";
use crate::logging::{LogLevel, raw_event};
use crate::ui::palette::*;
use crate::ui::state::Screen;
use crate::ui::widgets::*;

/// Content shown on the what's-new page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WhatsNewContent {
    /// Version these highlights belong to.
    pub version: String,
    /// Markdown-ish release notes (headings and `- ` bullets are rendered).
    pub notes: String,
}

impl Default for WhatsNewContent {
    fn default() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            notes: String::new(),
        }
    }
}

/// Demo release notes for the `whats-new` automation scenario.
pub(crate) const DEMO_NOTES: &str = "\
### 新增
- 应用内更新：在「设置 → 关于与更新」检查并安装新版本
- 更新检查支持 **Windows 系统代理**，下载后校验大小与 `SHA-256`
### 改进
- 文件列表采用 Windows 自然排序规则（`StrCmpLogicalW`）
- 排序支持未选择 / 升序 / 降序三态切换
### 修复
- 修复显示隐藏文件时隐藏项被强制排在最后
- 修复[安装版下载徽章](https://github.com/Yuuine/RFM)显示 404";

/// Decision made at startup for the what's-new page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartupWhatsNewDecision {
    /// Content to show (opens the tab) when present.
    pub content: Option<WhatsNewContent>,
    /// Whether `pending_whats_new` should be cleared and `last_shown_version`
    /// updated to the current version.
    pub record_shown: bool,
}

/// Pure startup decision for the what's-new page (unit tested).
pub(crate) fn plan_startup_whats_new(
    current: &str,
    show: bool,
    last: Option<&str>,
    pending: Option<&crate::config::WhatsNewEntry>,
) -> StartupWhatsNewDecision {
    match pending {
        Some(entry) if entry.version == current => StartupWhatsNewDecision {
            content: show.then(|| WhatsNewContent {
                version: entry.version.clone(),
                notes: entry.notes.clone(),
            }),
            record_shown: true,
        },
        Some(_) => StartupWhatsNewDecision {
            // Stale notes from an unrelated version; discard.
            content: None,
            record_shown: true,
        },
        None if last == Some(current) => StartupWhatsNewDecision {
            content: None,
            record_shown: false,
        },
        None => StartupWhatsNewDecision {
            content: (show && last.is_some()).then(|| WhatsNewContent {
                version: current.to_string(),
                notes: String::new(),
            }),
            record_shown: true,
        },
    }
}

impl AppShell {
    /// Opens (or activates) the 新功能 tab.
    pub(crate) fn open_whats_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.active.ui.screen, Screen::WhatsNew) {
            return;
        }
        let existing = self.tabs.iter().find_map(|entry| {
            entry
                .slot
                .as_ref()
                .filter(|slot| matches!(slot.ui.screen, Screen::WhatsNew))
                .map(|_| entry.id)
        });
        if let Some(id) = existing {
            self.activate_tab(id, window, cx);
            return;
        }
        if self.new_tab(window, cx).is_none() {
            return;
        }
        self.active.ui.screen = Screen::WhatsNew;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    /// Startup hook: opens the what's-new page once after an update when
    /// `show_whats_new` is enabled, and records `last_shown_version`.
    pub(crate) fn handle_startup_whats_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = env!("CARGO_PKG_VERSION").to_string();
        let show = self.settings.settings().show_whats_new;
        let last = self.settings.settings().last_shown_version.clone();
        let pending = self.settings.settings().pending_whats_new.clone();
        let decision = plan_startup_whats_new(&current, show, last.as_deref(), pending.as_ref());

        if decision.record_shown
            && self
                .settings
                .update(|settings| {
                    settings.pending_whats_new = None;
                    settings.last_shown_version = Some(current.clone());
                })
                .is_err()
        {
            self.log_event(
                LogLevel::Warn,
                "update",
                raw_event("whats_new_state_failed", &[("kind", "settings")]),
            );
        }

        if let Some(content) = decision.content {
            let version = content.version.clone();
            self.whats_new_content = content;
            self.open_whats_new_tab(window, cx);
            self.log_event(
                LogLevel::Info,
                "update",
                raw_event("whats_new_shown", &[("version", &version)]),
            );
        }
    }

    /// Renders the 新功能 tab page (restored simple layout) with a lightweight
    /// Markdown renderer for the release notes card.
    pub(crate) fn render_whats_new_page(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = cx.entity();
        let mono = cx.theme().mono_font_family.clone();
        let content = &self.whats_new_content;
        let notes = content.notes.trim();
        let view_close = view.clone();
        let close_button = btn("whats-new-close", "开始使用", BtnKind::Primary, 36., 24.).on_click(
            move |_, window, cx| {
                view_close.update(cx, |this, cx| this.close_active_tab(window, cx));
            },
        );

        let body = v_flex()
            .w_full()
            .px(px(44.))
            .pt(px(44.))
            .pb(px(36.))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(14.))
                    .child(app_icon_logo(48.))
                    .child(
                        v_flex().flex_1().min_w_0().child(
                            div()
                                .text_size(font_px(28.))
                                .font_weight(FontWeight::BOLD)
                                .line_height(font_px(38.))
                                .text_color(rgb(TEXT))
                                .child(format!("v{} 更新说明", content.version)),
                        ),
                    ),
            )
            .child(
                div()
                    .mt(px(28.))
                    .w_full()
                    .rounded(px(14.))
                    .bg(rgb(SECONDARY_BG))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .p(px(24.))
                    .child(render_markdown(notes, &mono)),
            )
            .child(
                h_flex()
                    .mt(px(24.))
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        div()
                            .id("whats-new-full-changelog")
                            .flex()
                            .items_center()
                            .occlude()
                            .cursor_pointer()
                            .text_size(font_px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(font_px(20.))
                            .text_color(rgb(PRIMARY))
                            .hover(|s| s.text_color(rgb(PRIMARY_HOVER)))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(move |_, _, cx| cx.open_url(FULL_CHANGELOG_URL))
                            .child("完整更新日志"),
                    )
                    .child(close_button),
            );

        h_flex()
            .id("whats-new-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(10.))
            .bg(rgb(BAR_BG))
            .child(
                v_flex()
                    .id("whats-new-panel")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .rounded(px(14.))
                    .bg(rgb(WHITE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .overflow_hidden()
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}

// ---------------------------------------------------------------------------
// Lightweight Markdown rendering (block structure + inline styles/links)
// ---------------------------------------------------------------------------

/// Block-level Markdown node.
#[derive(Clone, Debug, PartialEq, Eq)]
enum MarkdownBlock {
    Heading {
        level: usize,
        text: String,
    },
    Paragraph(String),
    Bullet {
        indent: usize,
        text: String,
    },
    Numbered {
        indent: usize,
        marker: String,
        text: String,
    },
    Quote(String),
    Code {
        lang: String,
        text: String,
    },
    Rule,
}

/// Inline style flags produced by the inline Markdown parser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
    strike: bool,
}

impl InlineStyle {
    fn is_plain(self) -> bool {
        !(self.bold || self.italic || self.code || self.link || self.strike)
    }
}

/// One styled inline run; `url` is set for clickable HTTP(S) links.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InlineSpan {
    text: String,
    style: InlineStyle,
    url: Option<String>,
}

fn parse_markdown(notes: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<String> = Vec::new();
    let mut lines = notes.lines();
    let flush_paragraph = |paragraph: &mut Vec<String>, blocks: &mut Vec<MarkdownBlock>| {
        if !paragraph.is_empty() {
            blocks.push(MarkdownBlock::Paragraph(paragraph.join(" ")));
            paragraph.clear();
        }
    };

    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            flush_paragraph(&mut paragraph, &mut blocks);
            let fence = if trimmed.starts_with("```") {
                "```"
            } else {
                "~~~"
            };
            let lang = trimmed[3..].trim().to_string();
            let mut code = String::new();
            for next in lines.by_ref() {
                if next.trim().starts_with(fence) {
                    break;
                }
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(next);
            }
            blocks.push(MarkdownBlock::Code { lang, text: code });
            continue;
        }
        if trimmed.is_empty() {
            flush_paragraph(&mut paragraph, &mut blocks);
            continue;
        }
        if is_horizontal_rule(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Rule);
            continue;
        }
        let start = line.trim_start();
        let hashes = start.chars().take_while(|ch| *ch == '#').count();
        if (1..=6).contains(&hashes) {
            if let Some(rest) = start[hashes..].strip_prefix(' ') {
                flush_paragraph(&mut paragraph, &mut blocks);
                let heading = rest.trim().trim_end_matches('#').trim();
                blocks.push(MarkdownBlock::Heading {
                    level: hashes,
                    text: localize_heading(heading),
                });
                continue;
            }
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Quote(rest.trim().to_string()));
            continue;
        }
        let leading = line.len() - start.len();
        let indent = (leading / 2).min(3);
        if let Some(text) = start
            .strip_prefix("- ")
            .or_else(|| start.strip_prefix("* "))
            .or_else(|| start.strip_prefix("+ "))
        {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Bullet {
                indent,
                text: text.trim().to_string(),
            });
            continue;
        }
        if let Some((marker, text)) = split_ordered_list(start) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Numbered {
                indent,
                marker: marker.to_string(),
                text: text.to_string(),
            });
            continue;
        }
        paragraph.push(trimmed.to_string());
    }
    flush_paragraph(&mut paragraph, &mut blocks);
    blocks
}

fn is_horizontal_rule(line: &str) -> bool {
    let compact: String = line.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact.len() >= 3
        && (compact.chars().all(|ch| ch == '-')
            || compact.chars().all(|ch| ch == '*')
            || compact.chars().all(|ch| ch == '_'))
}

fn split_ordered_list(line: &str) -> Option<(&str, &str)> {
    let digits = line.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let rest = &line[digits..];
    let delim = rest.chars().next()?;
    if delim != '.' && delim != ')' {
        return None;
    }
    let text = rest[delim.len_utf8()..].strip_prefix(' ')?;
    Some((&line[..digits + 1], text.trim()))
}

/// Maps common Keep-a-Changelog headings to Chinese; others are kept as-is.
fn localize_heading(heading: &str) -> String {
    match heading.trim().to_ascii_lowercase().as_str() {
        "added" => "新增".to_string(),
        "changed" => "变更".to_string(),
        "fixed" => "修复".to_string(),
        "removed" => "移除".to_string(),
        "security" => "安全".to_string(),
        "deprecated" => "弃用".to_string(),
        "documentation" | "docs" => "文档".to_string(),
        "performance" | "perf" => "性能".to_string(),
        "other" => "其他".to_string(),
        _ => heading.trim().to_string(),
    }
}

fn is_http_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn parse_link(input: &str) -> Option<(&str, &str, &str)> {
    let end_label = input.find(']')?;
    let label = &input[..end_label];
    let rest = input[end_label + 1..].strip_prefix('(')?;
    let end_url = rest.find(')')?;
    let target = rest[..end_url].trim();
    let url = target.split_whitespace().next().unwrap_or("");
    if url.is_empty() {
        return None;
    }
    Some((label, url, &rest[end_url + 1..]))
}

fn parse_inline(input: &str) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    parse_inline_into(input, InlineStyle::default(), &mut out);
    out
}

fn flush_inline(plain: &mut String, style: InlineStyle, out: &mut Vec<InlineSpan>) {
    if !plain.is_empty() {
        out.push(InlineSpan {
            text: std::mem::take(plain),
            style,
            url: None,
        });
    }
}

fn parse_inline_into(input: &str, style: InlineStyle, out: &mut Vec<InlineSpan>) {
    let mut rest = input;
    let mut plain = String::new();
    while !rest.is_empty() {
        // Backslash escapes.
        if let Some(after) = rest.strip_prefix('\\') {
            if let Some(ch) = after.chars().next() {
                plain.push(ch);
                rest = &after[ch.len_utf8()..];
                continue;
            }
        }
        // Images render their alt text; links are clickable for HTTP(S).
        if let Some(after) = rest.strip_prefix("![") {
            if let Some((label, url, remaining)) = parse_link(after) {
                flush_inline(&mut plain, style, out);
                let mut inner = Vec::new();
                parse_inline_into(
                    label,
                    InlineStyle {
                        link: true,
                        ..style
                    },
                    &mut inner,
                );
                let safe = is_http_url(url).then(|| url.to_string());
                for mut span in inner {
                    if span.url.is_none() && safe.is_some() {
                        span.url = safe.clone();
                    }
                    out.push(span);
                }
                rest = remaining;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('[') {
            if let Some((label, url, remaining)) = parse_link(after) {
                flush_inline(&mut plain, style, out);
                let label = if label.is_empty() { url } else { label };
                let mut inner = Vec::new();
                parse_inline_into(
                    label,
                    InlineStyle {
                        link: true,
                        ..style
                    },
                    &mut inner,
                );
                let safe = is_http_url(url).then(|| url.to_string());
                for mut span in inner {
                    if span.url.is_none() && safe.is_some() {
                        span.url = safe.clone();
                    }
                    out.push(span);
                }
                rest = remaining;
                continue;
            }
        }
        // Autolinks: <https://...>
        if let Some(after) = rest.strip_prefix('<') {
            if let Some(end) = after.find('>') {
                let url = &after[..end];
                if is_http_url(url) {
                    flush_inline(&mut plain, style, out);
                    out.push(InlineSpan {
                        text: url.to_string(),
                        style: InlineStyle {
                            link: true,
                            ..style
                        },
                        url: Some(url.to_string()),
                    });
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }
        // Inline code: `code`
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                let code = &after[..end];
                if !code.is_empty() {
                    flush_inline(&mut plain, style, out);
                    out.push(InlineSpan {
                        text: code.to_string(),
                        style: InlineStyle {
                            code: true,
                            ..style
                        },
                        url: None,
                    });
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }
        // Bold: **text** or __text__
        let bold_marker = if rest.starts_with("**") {
            Some("**")
        } else if rest.starts_with("__") {
            Some("__")
        } else {
            None
        };
        if let Some(marker) = bold_marker {
            let after = &rest[marker.len()..];
            if let Some(end) = after.find(marker) {
                let inner = &after[..end];
                if !inner.is_empty() {
                    flush_inline(&mut plain, style, out);
                    parse_inline_into(
                        inner,
                        InlineStyle {
                            bold: true,
                            ..style
                        },
                        out,
                    );
                    rest = &after[end + marker.len()..];
                    continue;
                }
            }
        }
        // Strikethrough: ~~text~~
        if let Some(after) = rest.strip_prefix("~~") {
            if let Some(end) = after.find("~~") {
                let inner = &after[..end];
                if !inner.is_empty() {
                    flush_inline(&mut plain, style, out);
                    parse_inline_into(
                        inner,
                        InlineStyle {
                            strike: true,
                            ..style
                        },
                        out,
                    );
                    rest = &after[end + 2..];
                    continue;
                }
            }
        }
        // Italic: *text*
        if let Some(after) = rest.strip_prefix('*') {
            if let Some(end) = after.find('*') {
                let inner = &after[..end];
                if !inner.is_empty() && !inner.starts_with(char::is_whitespace) {
                    flush_inline(&mut plain, style, out);
                    parse_inline_into(
                        inner,
                        InlineStyle {
                            italic: true,
                            ..style
                        },
                        out,
                    );
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }
        let ch = rest.chars().next().expect("rest is non-empty");
        plain.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    flush_inline(&mut plain, style, out);
}

fn inline_highlight(style: InlineStyle) -> HighlightStyle {
    HighlightStyle {
        color: if style.link {
            Some(rgb(PRIMARY).into())
        } else if style.code {
            Some(rgb(TEXT).into())
        } else {
            None
        },
        font_weight: style.bold.then_some(FontWeight::SEMIBOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        background_color: style.code.then_some(rgb(0xEAF2FB).into()),
        underline: style.link.then_some(UnderlineStyle {
            thickness: px(1.),
            color: Some(rgb(PRIMARY).into()),
            wavy: false,
        }),
        strikethrough: style.strike.then_some(StrikethroughStyle {
            thickness: px(1.),
            color: Some(rgb(TEXT_SECONDARY).into()),
        }),
        ..Default::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_inline(
    text: &str,
    id: &str,
    size: f32,
    line_height: f32,
    color: u32,
    mono: &SharedString,
) -> AnyElement {
    let spans = parse_inline(text);
    let mut plain = String::new();
    let mut highlights = Vec::new();
    let mut mono_ranges = Vec::new();
    let mut link_ranges = Vec::new();
    let mut urls = Vec::new();
    for span in spans {
        let start = plain.len();
        plain.push_str(&span.text);
        let end = plain.len();
        if !span.style.is_plain() {
            highlights.push((start..end, inline_highlight(span.style)));
        }
        if span.style.code {
            mono_ranges.push((start..end, mono.clone()));
        }
        if let Some(url) = span.url {
            link_ranges.push(start..end);
            urls.push(url);
        }
    }
    let mut styled = StyledText::new(SharedString::from(plain)).with_highlights(highlights);
    if !mono_ranges.is_empty() {
        styled = styled.with_font_family_overrides(mono_ranges);
    }
    let container = div()
        .text_size(font_px(size))
        .line_height(font_px(line_height))
        .text_color(rgb(color));
    if link_ranges.is_empty() {
        container.child(styled).into_any_element()
    } else {
        let interactive = InteractiveText::new(format!("md-inline-{id}"), styled).on_click(
            link_ranges,
            move |index, _window, cx| {
                if let Some(url) = urls.get(index) {
                    cx.open_url(url);
                }
            },
        );
        container
            .cursor_pointer()
            .child(interactive)
            .into_any_element()
    }
}

fn render_markdown(notes: &str, mono: &SharedString) -> AnyElement {
    let blocks = parse_markdown(notes);
    if blocks.is_empty() {
        return div()
            .text_size(font_px(14.))
            .line_height(font_px(22.))
            .text_color(rgb(TEXT_SECONDARY))
            .child("此版本未附带更新说明。")
            .into_any_element();
    }
    let mut column = v_flex().w_full().gap(px(6.));
    for (index, block) in blocks.into_iter().enumerate() {
        let id = index.to_string();
        match block {
            MarkdownBlock::Heading { level, text } => {
                let (size, line_height) = match level {
                    1 => (20., 28.),
                    2 => (17., 24.),
                    3 => (15., 22.),
                    _ => (14., 20.),
                };
                let mut heading = v_flex().w_full().child(render_inline(
                    &text,
                    &format!("h{id}"),
                    size,
                    line_height,
                    TEXT,
                    mono,
                ));
                if index > 0 {
                    heading = heading.mt(px(8.));
                }
                column = column.child(heading);
            }
            MarkdownBlock::Paragraph(text) => {
                column = column.child(div().w_full().child(render_inline(
                    &text,
                    &format!("p{id}"),
                    14.,
                    22.,
                    TEXT_SECONDARY,
                    mono,
                )));
            }
            MarkdownBlock::Bullet { indent, text } => {
                column = column.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap(px(8.))
                        .pl(px(indent as f32 * 16.))
                        .child(
                            div()
                                .mt(px(7.))
                                .size(px(5.))
                                .rounded_full()
                                .bg(rgb(PRIMARY))
                                .flex_shrink_0(),
                        )
                        .child(div().flex_1().min_w_0().child(render_inline(
                            &text,
                            &format!("b{id}"),
                            14.,
                            22.,
                            TEXT_SECONDARY,
                            mono,
                        ))),
                );
            }
            MarkdownBlock::Numbered {
                indent,
                marker,
                text,
            } => {
                column = column.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap(px(6.))
                        .pl(px(indent as f32 * 16.))
                        .child(
                            div()
                                .w(px(22.))
                                .flex_shrink_0()
                                .text_size(font_px(14.))
                                .line_height(font_px(22.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child(marker),
                        )
                        .child(div().flex_1().min_w_0().child(render_inline(
                            &text,
                            &format!("n{id}"),
                            14.,
                            22.,
                            TEXT_SECONDARY,
                            mono,
                        ))),
                );
            }
            MarkdownBlock::Quote(text) => {
                column = column.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap(px(10.))
                        .child(
                            div()
                                .w(px(3.))
                                .h(px(20.))
                                .rounded(px(2.))
                                .bg(rgb(PRIMARY_BORDER))
                                .flex_shrink_0(),
                        )
                        .child(div().flex_1().min_w_0().child(render_inline(
                            &text,
                            &format!("q{id}"),
                            14.,
                            22.,
                            TEXT_SECONDARY,
                            mono,
                        ))),
                );
            }
            MarkdownBlock::Code { lang, text } => {
                let mut code_box = v_flex()
                    .w_full()
                    .rounded(px(10.))
                    .bg(rgb(WHITE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .p(px(12.))
                    .gap(px(4.));
                if !lang.is_empty() {
                    code_box = code_box.child(
                        div()
                            .text_size(font_px(11.5))
                            .line_height(font_px(16.))
                            .text_color(rgb(TEXT_MUTED))
                            .child(lang),
                    );
                }
                code_box = code_box.child(
                    div()
                        .font_family(mono.clone())
                        .text_size(font_px(12.5))
                        .line_height(font_px(19.))
                        .text_color(rgb(TEXT))
                        .child(text),
                );
                column = column.child(code_box);
            }
            MarkdownBlock::Rule => {
                column = column.child(div().w_full().h(px(1.)).my(px(6.)).bg(rgb(DIVIDER)));
            }
        }
    }
    column.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::plan_startup_whats_new;
    use crate::config::WhatsNewEntry;

    #[test]
    fn first_launch_records_version_without_opening() {
        let decision = plan_startup_whats_new("0.1.1", true, None, None);
        assert!(decision.content.is_none());
        assert!(decision.record_shown);
    }

    #[test]
    fn same_version_does_nothing() {
        let decision = plan_startup_whats_new("0.1.1", true, Some("0.1.1"), None);
        assert!(decision.content.is_none());
        assert!(!decision.record_shown);
    }

    #[test]
    fn in_app_update_opens_with_cached_notes_once() {
        let pending = WhatsNewEntry {
            version: "0.2.0".to_string(),
            notes: "- 新功能".to_string(),
        };
        let decision = plan_startup_whats_new("0.2.0", true, Some("0.1.1"), Some(&pending));
        let content = decision.content.expect("opens what's-new");
        assert_eq!(content.version, "0.2.0");
        assert_eq!(content.notes, "- 新功能");
        assert!(decision.record_shown);

        let disabled = plan_startup_whats_new("0.2.0", false, Some("0.1.1"), Some(&pending));
        assert!(disabled.content.is_none());
        assert!(disabled.record_shown);
    }

    #[test]
    fn manual_update_opens_fallback_page_once() {
        let decision = plan_startup_whats_new("0.2.0", true, Some("0.1.1"), None);
        let content = decision.content.expect("opens fallback page");
        assert_eq!(content.version, "0.2.0");
        assert!(content.notes.is_empty());
        assert!(decision.record_shown);

        let disabled = plan_startup_whats_new("0.2.0", false, Some("0.1.1"), None);
        assert!(disabled.content.is_none());
        assert!(disabled.record_shown);
    }

    #[test]
    fn stale_pending_entry_is_discarded() {
        let pending = WhatsNewEntry {
            version: "0.2.0".to_string(),
            notes: "old".to_string(),
        };
        let decision = plan_startup_whats_new("0.3.0", true, Some("0.1.1"), Some(&pending));
        assert!(decision.content.is_none());
        assert!(decision.record_shown);
    }
}

#[cfg(test)]
mod markdown_tests {
    use super::{InlineStyle, MarkdownBlock, parse_inline, parse_markdown};

    #[test]
    fn markdown_blocks_parse_headings_lists_code_and_localize() {
        let blocks = parse_markdown(
            "### Added\n- 新功能\n- 支持 **代理**\n### Fixed\n1. 修复排序\n> 注意\n```rs\nfn main() {}\n```\n---\n普通段落",
        );
        assert_eq!(
            blocks,
            vec![
                MarkdownBlock::Heading {
                    level: 3,
                    text: "新增".to_string(),
                },
                MarkdownBlock::Bullet {
                    indent: 0,
                    text: "新功能".to_string(),
                },
                MarkdownBlock::Bullet {
                    indent: 0,
                    text: "支持 **代理**".to_string(),
                },
                MarkdownBlock::Heading {
                    level: 3,
                    text: "修复".to_string(),
                },
                MarkdownBlock::Numbered {
                    indent: 0,
                    marker: "1.".to_string(),
                    text: "修复排序".to_string(),
                },
                MarkdownBlock::Quote("注意".to_string()),
                MarkdownBlock::Code {
                    lang: "rs".to_string(),
                    text: "fn main() {}".to_string(),
                },
                MarkdownBlock::Rule,
                MarkdownBlock::Paragraph("普通段落".to_string()),
            ]
        );
    }

    #[test]
    fn inline_parser_handles_bold_code_and_links() {
        let spans = parse_inline("支持 **粗体** 和 `code` 与 [链接](https://example.com)");
        assert!(
            spans
                .iter()
                .any(|span| span.text == "粗体" && span.style.bold)
        );
        assert!(
            spans
                .iter()
                .any(|span| span.text == "code" && span.style.code)
        );
        let link = spans
            .iter()
            .find(|span| span.text == "链接")
            .expect("link span");
        assert_eq!(
            link.style,
            InlineStyle {
                link: true,
                ..Default::default()
            }
        );
        assert_eq!(link.url.as_deref(), Some("https://example.com"));
    }

    #[test]
    fn empty_notes_yield_no_blocks() {
        assert!(parse_markdown("   \n\n").is_empty());
    }
}
