//! The icons of the web version (ui/src/components/Icon.tsx): the same 24×24 stroke paths, drawn in any colour.
//! They are SVG, rasterized by `egui_extras`' loader (installed in `App::new`).

use eframe::egui::{self, Color32, ImageSource};

pub fn path(name: &str) -> &'static str {
    match name {
        "minus" => "M5 12h14",
        "plus" => "M12 5v14M5 12h14",
        "undo" => "M9 14L4 9l5-5M4 9h10a6 6 0 010 12h-3",
        "redo" => "M15 14l5-5-5-5M20 9H10a6 6 0 000 12h3",
        "domain" => "M4 4h16v16H4zM4 9h9V4",
        "trash" => "M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14M10 11v6M14 11v6",
        "up" => "M6 15l6-6 6 6",
        "down" => "M6 9l6 6 6-6",
        "right" => "M9 6l6 6-6 6",
        "x" => "M6 6l12 12M18 6L6 18",
        "service" => "M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01",
        "topic" => "M3 7l9-4 9 4-9 4-9-4zM3 12l9 4 9-4M3 17l9 4 9-4",
        "schema" => {
            "M8 4c-2 0-3 1-3 3v2c0 1-1 2-2 3 1 1 2 2 2 3v2c0 2 1 3 3 3M16 4c2 0 3 1 3 3v2c0 1 1 2 2 3-1 1-2 2-2 3v2c0 2-1 3-3 3"
        }
        "log" => "M6 3h9l4 4v14H6zM14 3v5h5M9 13h7M9 17h7",
        "let" => "M5 9h14M5 15h14",
        "assign" => "M5 9h14M5 15h14M15 5l4 4-4 4",
        "include" => {
            "M4 4h7v7H4zM13 13h7v7h-7zM11 7.500h2.500a2 2 0 012 2V13M13 16.500h-2.500a2 2 0 01-2-2V11"
        }
        "publish" => "M22 2L11 13M22 2l-7 20-4-9-9-4z",
        "publishLive" | "liveGrants" | "sessionTrace" | "sessionRevoke" => {
            "M12 13a1 1 0 100-2 1 1 0 000 2zM8.5 8.5a5 5 0 000 7M15.5 8.5a5 5 0 010 7M5.5 5.5a9 9 0 000 13M18.5 5.5a9 9 0 010 13"
        }
        "callRpc" => "M7 7h13l-4-4M17 17H4l4 4",
        "branch" => {
            "M6 3v12M18 9a3 3 0 100-6 3 3 0 000 6zM6 21a3 3 0 100-6 3 3 0 000 6zM18 9c0 6-12 3-12 6"
        }
        "forEach" => "M17 2l4 4-4 4M3 11V9a3 3 0 013-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 01-3 3H3",
        "respond" => "M20 4v7a4 4 0 01-4 4H4M9 10l-5 5 5 5",
        "signJwt" => "M4 7h16v10H4zM8 12h8M14 9l3 3-3 3",
        "verifyJwt" => "M4 7h16v10H4zM8 12l2.5 2.5L16 9",
        "jwks" => "M12 3a4 4 0 100 8 4 4 0 000-8zM12 11v10M12 17h3M12 20h2",
        "totpGenerate" => "M7 3h10v18H7zM11 18h2M10 8h4v4h-4z",
        "totpVerify" => "M7 3h10v18H7zM11 18h2M9.5 11l2 2 3.5-4",
        "recoveryCodes" => "M6 3h12v18H6zM9 8h6M9 12h6M9 16h4",
        "recoveryCodeUse" => "M6 3h12v18H6zM9 12l2 2 4-4",
        "passkeyRegisterStart" => "M9 11a3 3 0 100-6 3 3 0 000 6zM3 20c0-3 3-5 6-5M15 15h6M18 12v6",
        "passkeyRegisterFinish" => {
            "M9 11a3 3 0 100-6 3 3 0 000 6zM3 20c0-3 3-5 6-5M14 17l2.5 2.5L21 14"
        }
        "passkeyLoginStart" => {
            "M9 11a3 3 0 100-6 3 3 0 000 6zM3 20c0-3 3-5 6-5M15 12h6M18 9l3 3-3 3"
        }
        "passkeyLoginFinish" => "M9 11a3 3 0 100-6 3 3 0 000 6zM3 20c0-3 3-5 6-5M14 14l3 3 5-6",
        "imageSniff" => "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M9 9.5a1 1 0 100-2 1 1 0 000 2z",
        // A sheet: a frame, its header line and its first column.
        "xlsxRead" => "M4 5h16v14H4zM4 10h16M9 5v14M4 14.5h16",
        "objectPut" => "M12 16V4M7 9l5-5 5 5M4 20h16",
        "objectGet" => "M12 4v12M7 11l5 5 5-5M4 20h16",
        "objectPresignGet" => {
            "M10 14a4 4 0 005.7 0l3-3a4 4 0 00-5.7-5.7l-1 1M14 10a4 4 0 00-5.7 0l-3 3a4 4 0 005.7 5.7l1-1"
        }
        "objectPresignPut" => {
            "M10 14a4 4 0 005.7 0l3-3a4 4 0 00-5.7-5.7l-1 1M14 10a4 4 0 00-5.7 0l-3 3a4 4 0 005.7 5.7l1-1M12 21v-5M9.500 18.500L12 16l2.500 2.500"
        }
        "objectDelete" => "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5",
        "encrypt" => "M7 11V8a5 5 0 0110 0v3M5 11h14v10H5zM12 14v4M10 16h4",
        "decrypt" => "M7 11V8a5 5 0 019.6-2M5 11h14v10H5zM12 14v4",
        "verifyHmac" => "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6zM9 11h6M12 11v5",
        "rateLimit" => "M12 22a10 10 0 100-20 10 10 0 000 20zM12 6v6l4 2",
        "flag" => "M5 21V4M5 4h11l-2 4 2 4H5",
        "audit" => "M8 3h8l4 4v14H4V3h4zM8 9h8M8 13h8M8 17h5",
        "auditRead" => "M8 3h8l4 4v14H4V3h4zM9 14a3 3 0 106 0 3 3 0 00-6 0zM15 16l3 3",
        "nextNumber" => "M5 8h14M5 16h14M9 4L7 20M17 4l-2 16",
        "meter" => "M4 20V10M10 20V4M16 20v-7M22 20H2",
        "verifyChallenge" => "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6zM9 12l2 2 4-4",
        "checkQuota" => "M12 22a10 10 0 100-20 10 10 0 000 20zM12 7v5M12 16h.01",
        "apiKeyCreate" => "M15 7a4 4 0 11-3.9 4.900L3 20v-3h3v-3h3l2.100-2.100A4 4 0 0115 7z",
        "apiKeyVerify" => {
            "M12 3l8 3v6c0 5-3.500 8-8 9-4.500-1-8-4-8-9V6zM10 10a2 2 0 100 4 2 2 0 000-4zM12 12h5v2"
        }
        "apiKeyRevoke" => {
            "M15 7a4 4 0 11-3.900 4.900L3 20v-3h3v-3h3l2.100-2.100A4 4 0 0115 7zM17 17l4 4M21 17l-4 4"
        }
        "passwordStrength" => "M5 21V13M10 21V9M15 21V5M20 21V3",
        "hashPassword" => "M7 11V8a5 5 0 0110 0v3M5 11h14v10H5zM12 15v2",
        "verifyPassword" => "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6zM8.5 12l2.5 2.5L15.5 10",
        "randomToken" => "M3 8h18v8H3zM7 12h.01M12 12h.01M17 12h.01",
        "sha256" => "M4 9h16M4 15h16M10 3L8 21M16 3l-2 18",
        "pdfDocument" => "M6 3h9l4 4v14H6zM14 3v5h5M12 11v6M9 14h6",
        "pdfText" => "M5 6h14M5 10h14M5 14h14M5 18h8",
        "pdfColumns" => "M4 6h7M4 10h7M4 14h7M4 18h5M13 6h7M13 10h7M13 14h7M13 18h5",
        "pdfTable" => "M4 5h16v14H4zM4 10h16M4 14.500h16M10 5v14",
        "pdfFields" => "M4 7h6M4 12h6M4 17h6M14 7h6M16 12h4M13 17h7",
        "pdfImage" => "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M9 9.5a1 1 0 100-2 1 1 0 000 2z",
        "pdfSeparator" => "M4 12h16M8 5h8M8 19h8",
        "pdfRender" => "M6 3h9l4 4v14H6zM14 3v5h5M12 10v7M9 14l3 3 3-3",
        "fail" | "requirePermission" => "M12 22a10 10 0 100-20 10 10 0 000 20zM5 5l14 14",
        "httpCall" => {
            "M12 22a10 10 0 100-20 10 10 0 000 20zM2 12h20M12 2c3 3 4.500 6.500 4.500 10S15 19 12 22M12 2C9 5 7.500 8.500 7.500 12S9 19 12 22"
        }
        "code" => "M16 18l6-6-6-6M8 6l-6 6 6 6",
        "sql" => {
            "M4 6c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zM4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"
        }
        "table" => "M3 5h18v14H3zM3 10h18M9 5v14",
        "open" => "M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z",
        "save" => "M5 3h11l3 3v15H5zM8 3v6h8V3M8 21v-7h8v7",
        "export" => "M12 3v12M7 10l5 5 5-5M5 21h14",
        "folder" => "M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z",
        "folderOpen" => {
            "M3 18V7a2 2 0 012-2h4l2 2h7a2 2 0 012 2v2M3 18l2.5-7H21l-2.5 7a2 2 0 01-1.9 1.4H5a2 2 0 01-2-1.4z"
        }
        "file" => "M6 3h9l4 4v14H6zM14 3v5h5",
        "warn" => "M12 3l10 18H2zM12 10v5M12 18h.01",
        "error" => "M12 22a10 10 0 100-20 10 10 0 000 20zM12 7v6M12 16h.01",
        "ok" => "M12 22a10 10 0 100-20 10 10 0 000 20zM8 12l3 3 5-6",
        "copy" => "M9 9h11v11H9zM5 15V4h11",
        "sparkles" => {
            "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8zM19 16l.9 2.1L22 19l-2.1.9L19 22l-.9-2.1L16 19l2.1-.9z"
        }
        "grip" => "M9 5h.01M9 12h.01M9 19h.01M15 5h.01M15 12h.01M15 19h.01",
        "graph" => "M5 5h5v5H5zM14 14h5v5h-5zM10 7.5h4a3 3 0 013 3V14",
        "pods" => "M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5",
        "play" => "M7 4l13 8-13 8z",
        "stop" => "M6 6h12v12H6z",
        "restart" => "M21 12a9 9 0 11-3-6.7M21 4v5h-5",
        "plug" => "M9 2v6M15 2v6M6 8h12v4a6 6 0 01-12 0zM12 18v4",
        "update" => "M21 12a9 9 0 11-3-6.7M21 4v5h-5M12 8v5M9.5 10.5L12 8l2.5 2.5",
        "new" => "M6 3h9l4 4v14H6zM14 3v5h5M12 11v6M9 14h6",
        _ => "M12 12h.01",
    }
}

/// The icon as an image of `size` px, stroked with `color`.
pub fn icon(name: &str, size: f32, color: Color32) -> egui::Image<'static> {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="#{:02x}{:02x}{:02x}" stroke-opacity="{}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></svg>"##,
        color.r(),
        color.g(),
        color.b(),
        f32::from(color.a()) / 255.0,
        path(name),
    );
    let uri = format!(
        "bytes://icon/{name}/{:08x}.svg",
        u32::from_be_bytes(color.to_array())
    );
    egui::Image::new(ImageSource::Bytes {
        uri: uri.into(),
        bytes: svg.into_bytes().into(),
    })
    .fit_to_exact_size(egui::vec2(size, size))
}

/// Paints the icon at `rect` (for custom-painted widgets: the canvas, tiles).
pub fn paint(ui: &egui::Ui, name: &str, rect: egui::Rect, color: Color32) {
    icon(name, rect.width(), color).paint_at(ui, rect);
}
