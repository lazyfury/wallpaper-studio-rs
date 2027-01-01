//! Inline SVG icon set (24×24 stroke icons, Lucide-style, ISC-compatible
//! geometry). Drawn through `igui_svg`, so icons stay vector-crisp at any DPI.
//!
//! Not every icon in the set is used by the current UI yet.
#![allow(dead_code)]

macro_rules! icon {
    ($name:ident, $body:expr) => {
        pub const $name: &str = concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            $body,
            "</svg>"
        );
    };
}

icon!(PLAY, r##"<polygon points="6 3 20 12 6 21 6 3"/>"##);
icon!(
    UNDO,
    r##"<path d="M9 14 4 9l5-5"/><path d="M4 9h10a6 6 0 0 1 0 12h-3"/>"##
);
icon!(
    REDO,
    r##"<path d="m15 14 5-5-5-5"/><path d="M20 9H10a6 6 0 0 0 0 12h3"/>"##
);
icon!(
    PAUSE,
    r##"<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>"##
);
icon!(
    SPARKLES,
    r##"<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z"/><path d="M19 17l.6 1.6L21 19l-1.4.4L19 21l-.6-1.6L17 19l1.4-.4z"/>"##
);
icon!(
    SHUFFLE,
    r##"<path d="m18 14 4 4-4 4"/><path d="m18 2 4 4-4 4"/><path d="M2 18h1.973a4 4 0 0 0 3.3-1.7l5.454-8.6a4 4 0 0 1 3.3-1.7H22"/><path d="M2 6h1.972a4 4 0 0 1 3.6 2.2"/><path d="M22 18h-6.041a4 4 0 0 1-3.3-1.8l-.359-.45"/>"##
);
icon!(
    MOON,
    r##"<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>"##
);
icon!(
    SUN,
    r##"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/>"##
);
icon!(
    FOLDER,
    r##"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"##
);
icon!(
    SAVE,
    r##"<path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z"/><polyline points="17 21 17 13 7 13 7 21"/><polyline points="7 3 7 8 15 8"/>"##
);
icon!(
    DOWNLOAD,
    r##"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/>"##
);
icon!(
    FILE_IMAGE,
    r##"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7z"/><path d="M14 2v5h6"/><circle cx="10" cy="12" r="2"/><path d="M20 17l-3.5-3.5a1.5 1.5 0 0 0-2.1 0L8 20"/>"##
);
icon!(
    MONITOR,
    r##"<rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/>"##
);
icon!(
    PLUS,
    r##"<line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>"##
);
icon!(
    TYPE,
    r##"<polyline points="4 7 4 4 20 4 20 7"/><line x1="9" y1="20" x2="15" y2="20"/><line x1="12" y1="4" x2="12" y2="20"/>"##
);
icon!(
    IMAGE,
    r##"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>"##
);
icon!(
    LOGO,
    r##"<circle cx="12" cy="12" r="9"/><path d="m8 14 3-5 3 4 2.5-2.5"/>"##
);
icon!(
    TRASH,
    r##"<polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>"##
);
icon!(
    LAYERS,
    r##"<path d="m12 2 9 5-9 5-9-5z"/><path d="m3 12 9 5 9-5"/><path d="m3 17 9 5 9-5"/>"##
);
icon!(CHEVRON_LEFT, r##"<path d="m15 18-6-6 6-6"/>"##);
icon!(CHEVRON_RIGHT, r##"<path d="m9 18 6-6-6-6"/>"##);
icon!(
    HOME,
    r##"<path d="m3 9 9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><polyline points="9 22 9 12 15 12 15 22"/>"##
);
icon!(
    FRAME,
    r##"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M3 9h18M9 3v18"/>"##
);
icon!(
    INFO,
    r##"<circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/>"##
);

/// All icons, for the texture cache and parser unit tests.
pub const ALL: &[(&str, &str)] = &[
    ("play", PLAY),
    ("undo", UNDO),
    ("redo", REDO),
    ("pause", PAUSE),
    ("sparkles", SPARKLES),
    ("shuffle", SHUFFLE),
    ("moon", MOON),
    ("sun", SUN),
    ("folder", FOLDER),
    ("save", SAVE),
    ("download", DOWNLOAD),
    ("file-image", FILE_IMAGE),
    ("monitor", MONITOR),
    ("plus", PLUS),
    ("type", TYPE),
    ("image", IMAGE),
    ("logo", LOGO),
    ("trash", TRASH),
    ("layers", LAYERS),
    ("chevron-left", CHEVRON_LEFT),
    ("chevron-right", CHEVRON_RIGHT),
    ("home", HOME),
    ("frame", FRAME),
    ("info", INFO),
];

/// Index of a built-in icon in [`ALL`] (used to key its raster texture).
pub fn index_of(svg: &str) -> Option<usize> {
    ALL.iter().position(|(_, source)| *source == svg)
}
