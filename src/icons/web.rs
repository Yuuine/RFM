//! Static 24 px line icons shared by the native UI.
//!
//! The Web-ported glyphs keep the path data from
//! `playground/src/components/Icon.vue`, `ConnGlyph.vue`, `NavBar.vue` and
//! `ActivityDrawer.vue`; the supplements below (new file/folder, upload
//! folder, disconnect, appearance, success, link, eye-off, open folder) are
//! static 24-grid/1.75 round-stroke glyphs covering semantics the prototype
//! does not provide. No SVG markup is assembled at render time.

macro_rules! web_svg {
    ($path:literal) => {
        web_svg!($path, "1.75")
    };
    ($path:literal, $stroke:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width=""#,
            $stroke,
            r#"" stroke-linecap="round" stroke-linejoin="round"><path d=""#,
            $path,
            r#""/></svg>"#
        )
    };
}

pub(crate) const BACK: &str = web_svg!("M20 12H4m7-7-7 7 7 7");
pub(crate) const FORWARD: &str = web_svg!("M4 12h16m-7-7 7 7-7 7");
pub(crate) const UP: &str = web_svg!("M12 20V4m-7 7 7-7 7 7");
pub(crate) const DOWN: &str = web_svg!("M12 4v16m-7-7 7 7 7-7");
pub(crate) const REFRESH: &str = web_svg!("M20.5 9a9 9 0 1 0-.6 7M21 3v6h-6");
pub(crate) const HOME: &str = web_svg!("M3 10l9-7 9 7v9a2 2 0 0 1-2 2h-5v-8h-4v8H5a2 2 0 0 1-2-2Z");
pub(crate) const ROOT: &str = web_svg!(
    "M2 13.5 5.4 5Q5.8 4 7 4h10q1.2 0 1.6 1l3.4 8.5M4 13h16q2 0 2 2v3q0 2-2 2H4q-2 0-2-2v-3q0-2 2-2ZM6 16.5h.1M9 16.5h.1"
);
pub(crate) const SEARCH_SCOPE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6q0-1.5 1.5-1.5h4.2l1.8 2h5.8Q18 6.5 18 8v1H3Z"/><path d="M3 9h15v8.5Q18 19 16.5 19h-12Q3 19 3 17.5Z"/><path d="M7.5 12.5h5M10 12.5V16"/></svg>"#;

pub(crate) const NEW_FILE: &str = web_svg!("M5 3h9l5 5v13H5ZM13 3v6h6M12 12v6M9 15h6");
pub(crate) const NEW_FOLDER: &str =
    web_svg!("M2 6q0-2 2-2h6l3 3h7q2 0 2 2v9q0 2-2 2H4q-2 0-2-2ZM12 11v6M9 14h6");
pub(crate) const UPLOAD_FOLDER: &str =
    web_svg!("M2 6q0-2 2-2h6l3 3h7q2 0 2 2v9q0 2-2 2H4q-2 0-2-2ZM12 17v-6M9.5 13.5 12 11l2.5 2.5");
pub(crate) const RENAME: &str =
    web_svg!("m4 15 12-12q1-1 2 0l3 3q1 1 0 2L9 20l-6 1ZM14 5l5 5M14 21h7");
pub(crate) const DELETE: &str =
    web_svg!("M3 6h18M9 6V3h6v3M6 6l1 14q0 1 1 1h8q1 0 1-1l1-14M10 10v7m4-7v7");
pub(crate) const CONNECT: &str = web_svg!("M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0ZM12 17v4");
pub(crate) const DISCONNECT: &str = web_svg!(
    "m19 5 3-3M2 22l3-3M6.3 20.3a2.4 2.4 0 0 0 3.4 0L12 18l-6-6-2.3 2.3a2.4 2.4 0 0 0 0 3.4ZM7.5 13.5 10 11M10.5 16.5 13 14M12 6l6 6 2.3-2.3a2.4 2.4 0 0 0 0-3.4l-2.6-2.6a2.4 2.4 0 0 0-3.4 0Z"
);
pub(crate) const APPEARANCE: &str = web_svg!(
    "M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8zM13.5 6.5h.1M17.5 10.5h.1M6.5 12.5h.1M8.5 7.5h.1"
);
pub(crate) const DETAILS: &str = web_svg!(
    "M4 3.5H20Q22 3.5 22 5.5V18.5Q22 20.5 20 20.5H4Q2 20.5 2 18.5V5.5Q2 3.5 4 3.5ZM15 4V20"
);
pub(crate) const TRANSFER: &str = web_svg!("M7 3v17m-4-4 4 4 4-4M17 21V4m-4 4 4-4 4 4");
pub(crate) const LOG: &str =
    web_svg!("M5 3h14q1 0 1 1v16q0 1-1 1H5q-1 0-1-1V4q0-1 1-1ZM8 8h8M8 12h8M8 16h5");
pub(crate) const CLOSE: &str = web_svg!("M6 6l12 12M18 6 6 18");
pub(crate) const ALERT: &str =
    web_svg!("M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 7v6M12 16.5h.1");
pub(crate) const ERROR: &str =
    web_svg!("M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M9 9l6 6M15 9l-6 6");
pub(crate) const WARNING: &str =
    web_svg!("M12 3 2.7 19.5q-.6 1.1.7 1.5h17.2q1.3-.4.7-1.5ZM12 9v5M12 17.4h.1");
pub(crate) const SUCCESS: &str =
    web_svg!("M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M8.5 12l2.5 2.5 4.5-5");
pub(crate) const MORE: &str = web_svg!("M5 12h.1M12 12h.1M19 12h.1", "3.4");
pub(crate) const FILTER: &str = web_svg!("M3 5h18l-7 8v6l-4-2v-4Z");
pub(crate) const MINIMIZE: &str = web_svg!("M5 12h14");
pub(crate) const SQUARE: &str = web_svg!("M5 5h14v14H5Z");
pub(crate) const RESTORE: &str = web_svg!("M8 8h11v11H8ZM5 16H4q-1 0-1-1V4q0-1 1-1h11q1 0 1 1v1");
pub(crate) const PASTE: &str =
    web_svg!("M9 4H7q-1 0-1 1v14q0 1 1 1h10q1 0 1-1V5q0-1-1-1h-2M9 3h6v3H9ZM9 12h6M9 16h4");

pub(crate) const SEARCH: &str = web_svg!("M17.5 10.5a7 7 0 1 1-14 0 7 7 0 0 1 14 0ZM16 16l5 5");
pub(crate) const STAR: &str =
    web_svg!("m12 3 2.95 5.9 6.55 1-4.8 4.6 1.2 6.5-5.9-3.1L6.1 21l1.2-6.5-4.8-4.6 6.55-1Z");
pub(crate) const TERMINAL: &str =
    web_svg!("M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4ZM6 9l3 3-3 3m6 0h5");
pub(crate) const CHEVRON_DOWN: &str = web_svg!("m6 9 6 6 6-6");
pub(crate) const CHEVRON_RIGHT: &str = web_svg!("m9 6 6 6-6 6");
pub(crate) const PLUS: &str = web_svg!("M12 4v16M4 12h16");
pub(crate) const UPLOAD: &str =
    web_svg!("M4 15v4q0 2 2 2h12q2 0 2-2v-4M12 15V3M6.5 8.5 12 3l5.5 5.5");
pub(crate) const DOWNLOAD: &str =
    web_svg!("M4 16v3q0 2 2 2h12q2 0 2-2v-3M12 3v12M6.5 9.5 12 15l5.5-5.5");
pub(crate) const COPY: &str = web_svg!(
    "M10 9h10q1 0 1 1v10q0 1-1 1H10q-1 0-1-1V10q0-1 1-1ZM5 15H4q-1 0-1-1V4q0-1 1-1h10q1 0 1 1v1"
);
pub(crate) const FOLDER: &str = web_svg!("M2 6q0-2 2-2h6l3 3h7q2 0 2 2v9q0 2-2 2H4q-2 0-2-2Z");
pub(crate) const FOLDER_OPEN: &str = web_svg!(
    "m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"
);
pub(crate) const FILE: &str = web_svg!("M5 3h9l5 5v13H5ZM13 3v6h6M9 13h6M9 17h4");
pub(crate) const LINK: &str = web_svg!(
    "M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"
);
pub(crate) const SERVER: &str = web_svg!(
    "M4 3H20Q22 3 22 5V8Q22 10 20 10H4Q2 10 2 8V5Q2 3 4 3ZM4 14H20Q22 14 22 16V19Q22 21 20 21H4Q2 21 2 19V16Q2 14 4 14ZM6 6.5h.4M6 17.5h.4"
);
pub(crate) const LOCK: &str =
    web_svg!("M7 10V7a5 5 0 0 1 10 0v3M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2ZM12 14v3");
pub(crate) const EYE: &str =
    web_svg!("M2 12Q6 4.8 12 4.8T22 12Q18 19.2 12 19.2T2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0");
pub(crate) const EYE_OFF: &str = web_svg!(
    "M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49M14.084 14.158a3 3 0 0 1-4.242-4.242M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143M2 2l20 20"
);
pub(crate) const SETTINGS: &str = web_svg!(
    "M9.6 2h4.8l.6 2.5 2.1 1.3 2.5-.7 2.4 4.1-2 1.8v2l2 1.8-2.4 4.1-2.5-.7-2.1 1.3-.6 2.5H9.6L9 19.5l-2.1-1.3-2.5.7L2 14.8 4 13v-2L2 9.2l2.4-4.1 2.5.7L9 4.5ZM15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0"
);
pub(crate) const INFO: &str = web_svg!("M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 11v5M12 7v.2");
pub(crate) const CHECK: &str = web_svg!("m4 12 5 5L20 6");
pub(crate) const LIST: &str = web_svg!("M9 5h12M9 12h12M9 19h12M3 5h.8M3 12h.8M3 19h.8");
pub(crate) const SHIELD: &str = web_svg!("M12 2 21 6v5q0 7-9 11-9-4-9-11V6ZM8 12l3 3 5-6");
pub(crate) const CODE: &str = web_svg!("m8 7-5 5 5 5m8-10 5 5-5 5m-3-13-3 16");
