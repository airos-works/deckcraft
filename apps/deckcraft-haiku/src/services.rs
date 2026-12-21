//! The app's system services on air/OS: Open and Save panels (`BFilePanel`), the clipboard
//! (`BClipboard`: text, HTML and pictures, as PNG and archived BBitmaps), links, printing (the
//! print kit, `src/print.rs`), and making DeckCraft the preferred application for presentations
//! (`BMimeType`).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use deckcraft_ui_egui::Services;

use crate::host;
use crate::print;

/// The application's signature (also in `DeckCraft.rdef`).
pub const SIGNATURE: &str = "application/x-vnd.storytold-DeckCraft";

/// The presentation types DeckCraft opens: it becomes their preferred application on start where
/// none is set ([`claim_document_types`]), so a double-click in Tracker opens them.
const DOCUMENT_TYPES: &[&str] = &[
    "application/x-deckcraft",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.openxmlformats-officedocument.presentationml.template",
    "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
];

pub fn claim_document_types() {
    host::claim_types(SIGNATURE, DOCUMENT_TYPES);
}

/// The file panels. The app asks for a path and waits for it (`Services::pick_open` returns
/// one), so the interface thread waits for the panel's answer; whatever else the window sends
/// meanwhile is kept for the shell, in order.
fn clip_text(mime: &str) -> Option<String> {
    let bytes = host::clipboard_get(mime)?;
    let s = String::from_utf8_lossy(&bytes).trim_end_matches('\0').to_string();
    (!s.is_empty()).then_some(s)
}

/// The clipboard's plain text.
pub fn clipboard_text() -> Option<String> {
    clip_text("text/plain")
}

/// Picture types other programs put on the clipboard encoded, best first.
const PICTURE_TYPES: [&str; 6] = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/tiff"];

/// Larger encoded pictures on the clipboard are not read.
const MAX_PICTURE_BYTES: usize = 256 << 20;

/// Whether there's a picture to paste (the shell's Paste with no text on the clipboard).
pub fn clipboard_has_picture() -> bool {
    host::clipboard_has_picture(&PICTURE_TYPES)
}

fn png_of(width: usize, height: usize, rgba: Vec<u8>) -> Option<Vec<u8>> {
    let img = image::RgbaImage::from_raw(u32::try_from(width).ok()?, u32::try_from(height).ok()?, rgba)?;
    let mut png = Vec::new();
    match img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png) {
        Ok(()) => Some(png),
        Err(e) => {
            log::warn!("clipboard picture: {e}");
            None
        }
    }
}

/// The text DeckCraft copies with shapes (`OBJECTS_MARKER` in deckcraft-ui-egui), beside their
/// picture for other programs (`shell::copy_picture`).
pub const OBJECTS_MARKER: &str = "\u{2060}";

/// The clipboard's picture as PNG (what the editor's `clipboard_image` takes): a BBitmap
/// another Haiku program copied (ShowImage, Screenshot, WonderBrush, airShot), else PNG, else
/// another encoded picture, converted. Not the picture of shapes DeckCraft copied: pasting
/// those pastes the shapes themselves.
fn clipboard_image() -> Option<Vec<u8>> {
    if clipboard_text().as_deref() == Some(OBJECTS_MARKER) {
        return None;
    }
    if let Some((w, h, rgba)) = host::clipboard_bitmap() {
        return png_of(w, h, rgba);
    }
    if let Some(png) = host::clipboard_get("image/png") {
        return Some(png);
    }
    let bytes = PICTURE_TYPES[1..].iter().find_map(|m| host::clipboard_get(m)).filter(|b| b.len() <= MAX_PICTURE_BYTES)?;
    match image::load_from_memory(&bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width() as usize, rgba.height() as usize);
            png_of(w, h, rgba.into_raw())
        }
        Err(e) => {
            log::warn!("clipboard picture: {e}");
            None
        }
    }
}

/// Native panels, clipboard and Media Kit output for the unchanged presentation editor.
///
/// Of the asynchronous hooks only `inbox` is set: the shell reads files dropped on the window on
/// a thread and delivers them there (`Shell::open_files`). `open_async` and `download` are the
/// web's stand-ins for a file panel; the editor asks them only when `pick_open` / `pick_save`
/// are missing, and it opens a presentation picked in the Open panel in the background itself
/// (`open_path_in_background`), so the panels stay.
/// File › Print's Print: the PDF of the Print page's pages (slides, notes pages or handouts, on
/// its paper) drawn into a `BPrintJob` on a worker. DeckCraft's Print page has no printer list,
/// so the system's print setup asks for the printer (its window has the printer menu) and then
/// shows that printer's page and job setup (paper, copies, the driver's options); their answers
/// are kept for each printer in `printers` (`~/config/settings/DeckCraft/printers`).
fn submit_print(title: &str, pdf: Vec<u8>, printers: Option<PathBuf>) -> Receiver<Result<String, String>> {
    let (tx, rx) = channel();
    // libprint's PostScript and PCL drivers start in monochrome: slides print in colour unless
    // the printer's job setup says otherwise.
    let options = print::Options { title: title.to_owned(), setup: true, color: true, ..print::Options::default() };
    let store = print::Store::new(printers);
    let spawned = std::thread::Builder::new().name("print".into()).spawn(move || {
        let started = std::time::Instant::now();
        let result = print::print_pdf(None, pdf, &options, &store);
        match &result {
            Ok(receipt) => log::info!("printed in {:.1} s: {receipt}", started.elapsed().as_secs_f32()),
            Err(e) => log::warn!("printing: {e}"),
        }
        let _ = tx.send(result.map_err(|e| if e == print::Error::Cancelled { String::new() } else { e.to_string() }));
    });
    if let Err(e) = spawned {
        log::error!("starting the print worker: {e}");
    }
    rx
}

/// The app's services; `printers` keeps each printer's setup answers (none: not kept).
pub fn services(printers: Option<PathBuf>) -> Services {
    Services { print: Some(Box::new(move |title, pdf| submit_print(title, pdf, printers.clone()))), ..Default::default() }
}

use craft::platform::clipboard::{BITMAP, ClipboardBackend, ClipboardError, ClipboardImage, Flavor, HTML, MATHML, TEXT};
pub struct NativeClipboard;

impl ClipboardBackend for NativeClipboard {
    fn write(&mut self, flavors: &[Flavor]) -> Result<usize, ClipboardError> {
        let text = |mime: &str| flavors.iter().find(|f| f.mime == mime).and_then(|f| std::str::from_utf8(&f.data).ok());
        for (i, f) in flavors.iter().enumerate() {
            if matches!(f.mime.as_ref(), TEXT | HTML | MATHML) && host::clipboard_set(text(TEXT).unwrap_or_default(), text(HTML)) {
                return Ok(i);
            }
            if let Some(image) = f.rgba8_image() {
                use image::ImageEncoder;
                let mut png = Vec::new();
                image::codecs::png::PngEncoder::new(&mut png)
                    .write_image(&image.rgba, image.width, image.height, image::ExtendedColorType::Rgba8)
                    .map_err(|_| ClipboardError::Unavailable)?;
                if host::clipboard_set_image(None, &png, &image.rgba, image.width as usize, image.height as usize) {
                    return Ok(i);
                }
            } else if f.mime == "image/png"
                && let Ok(img) = image::load_from_memory(&f.data)
            {
                let pixels = img.into_rgba8();
                if host::clipboard_set_image(None, &f.data, pixels.as_raw(), pixels.width() as usize, pixels.height() as usize) {
                    return Ok(i);
                }
            }
        }
        if flavors.is_empty() && host::clipboard_set("", None) {
            return Ok(0);
        }
        Err(ClipboardError::Unavailable)
    }

    fn read(&mut self, mimes: &[&str], limit: u64) -> Result<Option<Flavor>, ClipboardError> {
        for &mime in mimes {
            if mime == BITMAP {
                if let Some(image) = self.read_image(limit)? {
                    return Ok(Some(Flavor::rgba8(&image)));
                }
            } else if let Some(bytes) = host::clipboard_get(mime) {
                if bytes.len() as u64 > limit {
                    return Err(ClipboardError::TooLarge { limit });
                }
                return Ok(Some(Flavor::new(mime.to_owned(), bytes)));
            }
        }
        Ok(None)
    }

    fn read_image(&mut self, limit: u64) -> Result<Option<ClipboardImage>, ClipboardError> {
        if clipboard_text().as_deref() == Some(OBJECTS_MARKER) {
            return Ok(None);
        }
        if let Some((width, height, rgba)) = host::clipboard_bitmap() {
            if rgba.len() as u64 > limit {
                return Err(ClipboardError::TooLarge { limit });
            }
            return Ok(Some(ClipboardImage { width: width as u32, height: height as u32, rgba }));
        }
        for mime in ["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp"] {
            if let Some(bytes) = host::clipboard_get(mime) {
                if bytes.len() as u64 > limit {
                    return Err(ClipboardError::TooLarge { limit });
                }
                let mut reader =
                    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| ClipboardError::Unavailable)?;
                let mut limits = image::Limits::default();
                limits.max_alloc = Some(limit);
                reader.limits(limits);
                if let Ok(img) = reader.decode() {
                    if u64::from(img.width()) * u64::from(img.height()) > limit / 4 {
                        return Err(ClipboardError::TooLarge { limit });
                    }
                    return Ok(Some(ClipboardImage { width: img.width(), height: img.height(), rgba: img.into_rgba8().into_raw() }));
                }
            }
        }
        Ok(None)
    }

    fn read_files(&mut self, limit: usize) -> Result<Option<Vec<std::path::PathBuf>>, ClipboardError> {
        let Some(bytes) = host::clipboard_get("text/uri-list") else { return Ok(None) };
        let paths: Vec<_> = String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|line| line.strip_prefix("file://"))
            .filter(|p| p.starts_with('/'))
            .map(std::path::PathBuf::from)
            .collect();
        if paths.len() > limit {
            return Err(ClipboardError::TooLarge { limit: limit as u64 });
        }
        Ok(Some(paths))
    }

    fn has(&mut self, mimes: &[&str]) -> bool {
        mimes.iter().any(|&m| if m == BITMAP { clipboard_has_picture() } else { host::clipboard_get(m).is_some() })
    }
}
