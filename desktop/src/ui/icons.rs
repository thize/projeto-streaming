//! Ícones de traço do protótipo, embutidos no executável.
use gpui::{AssetSource, SharedString, Styled, Svg, px, rgb, svg};
use std::borrow::Cow;

const ICONS: &[(&str, &str)] = &[
    (
        "pc",
        r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>"#,
    ),
    (
        "star",
        r#"<path d="M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8L3.5 9.7l5.9-.9z"/>"#,
    ),
    (
        "star-fill",
        r#"<path fill="black" d="M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8L3.5 9.7l5.9-.9z"/>"#,
    ),
    (
        "shield",
        r#"<path d="M12 3l7 3v5c0 4.5-3 8.5-7 10-4-1.5-7-5.5-7-10V6z"/>"#,
    ),
    (
        "lock",
        r#"<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 018 0v3"/>"#,
    ),
    ("play", r#"<path d="M7 5l12 7-12 7z"/>"#),
    (
        "gear",
        r#"<path d="M10.03 4.66 L10.4 1.93 L13.6 1.93 L13.97 4.66 L15.8 5.42 L18 3.75 L20.25 6 L18.58 8.2 L19.34 10.03 L22.07 10.4 L22.07 13.6 L19.34 13.97 L18.58 15.8 L20.25 18 L18 20.25 L15.8 18.58 L13.97 19.34 L13.6 22.07 L10.4 22.07 L10.03 19.34 L8.2 18.58 L6 20.25 L3.75 18 L5.42 15.8 L4.66 13.97 L1.93 13.6 L1.93 10.4 L4.66 10.03 L5.42 8.2 L3.75 6 L6 3.75 L8.2 5.42z"/><circle cx="12" cy="12" r="3.2"/>"#,
    ),
    (
        "copy",
        r#"<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 012-2h9"/>"#,
    ),
    ("x", r#"<path d="M6 6l12 12M18 6L6 18"/>"#),
    ("check", r#"<path d="M5 13l4 4L19 7"/>"#),
    (
        "warn",
        r#"<path d="M12 4l9.5 16h-19z"/><path d="M12 10v4M12 17.5h.01"/>"#,
    ),
    (
        "mouse",
        r#"<rect x="6" y="3" width="12" height="18" rx="6"/><path d="M12 7v4"/>"#,
    ),
    (
        "mic",
        r#"<rect x="9" y="3" width="6" height="12" rx="3"/><path d="M5 11a7 7 0 0014 0M12 18v3"/>"#,
    ),
    (
        "cam",
        r#"<rect x="3" y="7" width="13" height="10" rx="2"/><path d="M16 11l5-3v8l-5-3"/>"#,
    ),
    (
        "clip",
        r#"<rect x="6" y="4" width="12" height="17" rx="2"/><path d="M9 3h6v4H9z"/>"#,
    ),
    (
        "grid",
        r#"<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>"#,
    ),
    (
        "search",
        r#"<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>"#,
    ),
    ("trash", r#"<path d="M4 7h16M6 7l1 13h10l1-13M9 7V4h6v3"/>"#),
    ("edit", r#"<path d="M4 20h4l11-11-4-4L4 16z"/>"#),
    ("chart", r#"<path d="M3 3v18h18M7 14l4-4 3 3 6-6"/>"#),
    (
        "term",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 9l3 3-3 3M13 15h4"/>"#,
    ),
    ("power", r#"<path d="M12 3v9M6.3 7a8 8 0 1011.4 0"/>"#),
    ("refresh", r#"<path d="M20 11a8 8 0 10-2 6M20 5v6h-6"/>"#),
    (
        "sun",
        r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#,
    ),
    (
        "moon",
        r#"<path d="M20 14.5A8.5 8.5 0 019.5 4a8.5 8.5 0 1010.5 10.5z"/>"#,
    ),
    ("pause", r#"<path d="M8 5v14M16 5v14"/>"#),
    (
        "reset",
        r#"<path d="M4 4v6h6"/><path d="M5 10a8 8 0 111 7"/>"#,
    ),
    ("strike", r#"<line x1="4" y1="20" x2="20" y2="4"/>"#),
    ("chev", r#"<path d="M6 9l6 6 6-6"/>"#),
    ("win-min", r#"<path d="M4 12h16"/>"#),
    ("win-max", r#"<path d="M5 5h14v14H5z"/>"#),
    ("win-restore", r#"<path d="M4 8h12v12H4zM8 8V4h12v12h-4"/>"#),
    ("win-close", r#"<path d="M5 5l14 14M19 5L5 19"/>"#),
];

/// Degradê radial usado como máscara (o GPUI não desenha degradê radial).
const GLOW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 420 320" width="420" height="320"><defs><radialGradient id="g" cx="0" cy="1" r="1"><stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#000" stop-opacity="0"/></radialGradient></defs><rect width="420" height="320" fill="url(#g)"/></svg>"##;

pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "stream.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/stream-96.png"
            ))));
        }
        if path == "fx/glow.svg" {
            return Ok(Some(Cow::Borrowed(GLOW)));
        }
        let Some(name) = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"))
        else {
            return Ok(None);
        };
        Ok(ICONS.iter().find(|(n, _)| *n == name).map(|(_, body)| {
            Cow::Owned(
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#
                )
                .into_bytes(),
            )
        }))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .map(|(n, _)| SharedString::from(format!("icons/{n}.svg")))
            .collect())
    }
}

pub(crate) fn icon(name: &str, size: f32, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_load_by_path() {
        assert!(Assets.load("icons/pc.svg").unwrap().is_some());
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
        assert_eq!(Assets.list("").unwrap().len(), ICONS.len());
    }
}
