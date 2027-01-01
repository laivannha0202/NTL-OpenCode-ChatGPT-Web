//! Images, PDFs and text files the user chose on purpose, made safe before ChatGPT may see them.
//!
//! Decoders are where a hostile file attacks, so images and PDFs are only ever parsed by a child of this binary inside
//! bubblewrap: no network, no home, bounded memory and time. What comes back is freshly encoded, so nothing hidden in
//! the original (EXIF, GPS, comments) can travel with it.
use crate::config::{Paths, WebMode};
use crate::evidence;
use crate::policy;
use crate::relay::{self, Fate, Link};
use crate::util::{NtlError, Res, atomic_write, broken, clip, err, fault, io, now, private_dir, random_hex, sha256, sync_dir};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const MAX_FILE: usize = 12 * 1024 * 1024;
const MAX_FILES: usize = 8;
const MAX_TOTAL: usize = 32 * 1024 * 1024;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_PAGES: usize = 10;
/// Pages of all PDFs of one request together. Each is a picture ChatGPT has to open with a call of its own.
const MAX_ALL_PAGES: usize = 40;
const MAX_TEXT: usize = 256 * 1024;
const MAX_SIDE: u32 = 1568;
const PDF_SIDE: u32 = 2304;
// One 24-bit PNG page at PDF_SIDE, with room for PNG framing and deflate overhead.
const MAX_POPPLER_PAGE: usize = 3 * PDF_SIDE as usize * PDF_SIDE as usize + 256 * 1024;
const KEEP_PNG: usize = 3 * 512 * 1024;
const MAX_IMAGE: usize = 2 * 1024 * 1024;
const MAX_NAME: usize = 80;
const PER_FILE: Duration = Duration::from_secs(20);
/// Ten page images, their text and the header fit many times over.
const MAX_REPLY: usize = MAX_PAGES * MAX_IMAGE + MAX_TEXT + 16 * 1024;
const TRAY_TTL: u64 = 3600;
const PDF_TOOLS: [&str; 3] = ["/usr/bin/pdfinfo", "/usr/bin/pdftoppm", "/usr/bin/pdftotext"];

pub struct Input {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Image,
    PdfPage,
    PdfText,
    Text,
}

impl Kind {
    fn is_text(self) -> bool {
        matches!(self, Self::PdfText | Self::Text)
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Page {
    number: usize,
    total: usize,
}

/// Thousandths of the rendered page, measured from its top left after PDF rotation.
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Region {
    fn valid(self) -> bool {
        self.width > 0
            && self.height > 0
            && self.x.saturating_add(self.width) <= 1000
            && self.y.saturating_add(self.height) <= 1000
    }
}

pub struct Media {
    /// The name ChatGPT asks for it by.
    pub id: String,
    /// The file the user chose, which may have become several of these. Choosing the same file twice makes two.
    pub input: String,
    /// Size of that file as the user chose it. The limits count this, never what is left after shrinking.
    pub source_bytes: u64,
    /// It waited in the tray.
    pub tray: bool,
    pub name: String,
    pub kind: Kind,
    pub mime: String,
    pub bytes: Vec<u8>,
    /// Zero for text.
    pub width: u32,
    pub height: u32,
    pub source_sha256: String,
    page: Option<Page>,
    /// What was changed on the way, in words for the user. Empty when nothing is worth saying.
    pub note: String,
}

/// What the sandboxed worker says about each blob that follows its header line.
#[derive(Serialize, Deserialize)]
struct Part {
    kind: Kind,
    mime: String,
    width: u32,
    height: u32,
    len: usize,
    note: String,
    page: Option<Page>,
}

#[derive(Serialize, Deserialize)]
struct Reply {
    error: Option<(String, String)>,
    parts: Vec<Part>,
}

enum Format {
    Image,
    Pdf,
    Text,
}

/// The content decides; a name can say anything.
fn sniff(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
    {
        Some(Format::Image)
    } else if bytes.starts_with(b"%PDF-") {
        Some(Format::Pdf)
    } else if !bytes.is_empty() && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        Some(Format::Text)
    } else {
        None
    }
}

/// The last path component without anything that could disguise it. Not yet shortened, so that checks see the suffix.
fn base_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    match clean.trim() {
        "" | "." | ".." => "tệp".into(),
        n => n.into(),
    }
}

/// At most `max` characters, keeping the extension.
fn shorten(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        return name.into();
    }
    let ext = name.rfind('.').map(|i| &name[i..]).filter(|e| e.chars().count() <= 10).unwrap_or("");
    let head: String = name.chars().take(max - ext.chars().count()).collect();
    head + ext
}

/// What one request asks of the limits, from one of its two sources.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Load {
    files: usize,
    /// As the user chose them.
    bytes: u64,
    /// As they are kept and sent.
    kept: u64,
    pages: usize,
}

impl Load {
    /// `items`: the file each belongs to, that file's size, the size kept, and whether it is a page.
    fn of<'a>(items: impl Iterator<Item = (&'a str, u64, u64, bool)>) -> Self {
        let mut seen = BTreeSet::new();
        items.fold(Self::default(), |mut sum, (input, source, kept, page)| {
            if seen.insert(input) {
                sum.files += 1;
                sum.bytes = sum.bytes.saturating_add(source);
            }
            sum.kept = sum.kept.saturating_add(kept);
            sum.pages += usize::from(page);
            sum
        })
    }

    fn of_media(media: &[Media]) -> Self {
        Self::of(media.iter().map(counted))
    }
}

/// The one place that says how much a request may carry, whichever way its files came. Sums stop at the largest number
/// instead of starting again from zero, so nothing gets under a limit by going far over it.
fn fits(direct: Load, tray: Load) -> Res<()> {
    let files = direct.files.saturating_add(tray.files);
    let bytes = direct.bytes.saturating_add(tray.bytes);
    let kept = direct.kept.saturating_add(tray.kept);
    let pages = direct.pages.saturating_add(tray.pages);
    if files <= MAX_FILES && bytes <= MAX_TOTAL as u64 && kept <= MAX_TOTAL as u64 && pages <= MAX_ALL_PAGES {
        return Ok(());
    }
    err(
        "LIMIT",
        format!(
            "quá giới hạn một yêu cầu: {files} tệp, {} ({} tệp gửi trực tiếp, {} tệp trong khay), {pages} trang PDF, {} sau xử lý. \
             Giới hạn: {MAX_FILES} tệp, 32 MiB gốc, 32 MiB sau xử lý, {MAX_ALL_PAGES} trang PDF. Chưa gửi gì, khay còn nguyên. \
             Bỏ bớt: /ntl-files remove <id>, hoặc remove all",
            size(bytes),
            direct.files,
            tray.files,
            size(kept),
        ),
    )
}

/// Bytes for people, never rounded down to a limit that was passed by one byte.
fn size(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    match bytes {
        b if b < 1024 => format!("{b} byte"),
        b if b < MIB => format!("{} KiB", b.div_ceil(1024)),
        b if b % MIB == 0 => format!("{} MiB", b / MIB),
        b => format!("{},{:02} MiB ({b} byte)", b / MIB, b % MIB * 100 / MIB),
    }
}

/// Order of the result follows `inputs`; a PDF expands to its pages followed by its text. All or nothing.
pub fn prepare(inputs: Vec<Input>) -> Res<Vec<Media>> {
    if let Some(big) = inputs.iter().find(|i| i.bytes.len() > MAX_FILE) {
        let size = size(big.bytes.len() as u64);
        return err("LIMIT", format!("{}: {size}, lớn hơn 12 MiB. Thu nhỏ hoặc cắt bớt rồi thử lại", base_name(&big.name)));
    }
    let bytes = inputs.iter().fold(0u64, |sum, i| sum.saturating_add(i.bytes.len() as u64));
    fits(Load { files: inputs.len(), bytes, ..Load::default() }, Load::default())?;
    // Everything that can be refused without decoding is refused before any decoding starts.
    let mut checked = Vec::with_capacity(inputs.len());
    for input in inputs {
        let full = base_name(&input.name);
        let Some(format) = sniff(&input.bytes) else {
            return err("UNSUPPORTED", format!("{full}: chỉ nhận PNG, JPEG, WebP, PDF hoặc văn bản UTF-8"));
        };
        match format {
            Format::Text => {
                if input.bytes.len() > MAX_TEXT {
                    return err("LIMIT", format!("{full}: tệp chữ lớn hơn 256 KiB. Cắt lấy phần cần thiết"));
                }
                if policy::is_sensitive(&full) {
                    return err("POLICY", format!("{full}: tên tệp thuộc loại nhạy cảm, ntl không gửi đi"));
                }
                if policy::has_secret(&String::from_utf8_lossy(&input.bytes)) {
                    return err("SECRET", format!("{full}: có vẻ chứa khóa hoặc mật khẩu. Xóa chúng khỏi tệp rồi thử lại"));
                }
            }
            Format::Pdf => {
                if let Some(tool) = PDF_TOOLS.iter().find(|t| !Path::new(t).exists()) {
                    return err("PDF_UNSUPPORTED", format!("thiếu {tool}. Cài gói poppler-utils rồi thử lại"));
                }
            }
            Format::Image => {}
        }
        checked.push((shorten(&full, MAX_NAME), format, input.bytes));
    }
    let mut out = vec![];
    for (name, format, bytes) in checked {
        let source = sha256(&bytes);
        let (input, source_bytes) = (random_hex(6)?, bytes.len() as u64);
        let media = |name: String, part: Part, bytes: Vec<u8>| -> Res<Media> {
            Ok(Media {
                id: format!("att_{}", random_hex(6)?),
                input: input.clone(),
                source_bytes,
                tray: false,
                name,
                kind: part.kind,
                mime: part.mime,
                bytes,
                width: part.width,
                height: part.height,
                source_sha256: source.clone(),
                page: part.page,
                note: part.note,
            })
        };
        match format {
            Format::Text => {
                let part = Part {
                    kind: Kind::Text,
                    mime: "text/plain".into(),
                    width: 0,
                    height: 0,
                    len: 0,
                    note: String::new(),
                    page: None,
                };
                out.push(media(name, part, bytes)?);
            }
            Format::Image => {
                for (part, data) in sandboxed("image", &name, &bytes)? {
                    out.push(media(name.clone(), part, data)?);
                }
            }
            Format::Pdf => {
                for (part, data) in sandboxed("pdf", &name, &bytes)? {
                    let title = if let Some(page) = part.page {
                        let tail = format!(" (trang {})", page.number);
                        shorten(&name, MAX_NAME - tail.chars().count()) + &tail
                    } else {
                        if policy::has_secret(&String::from_utf8_lossy(&data)) {
                            return err("SECRET", format!("{name}: PDF có vẻ chứa khóa hoặc mật khẩu, ntl không gửi đi"));
                        }
                        name.clone()
                    };
                    out.push(media(title, part, data)?);
                }
            }
        }
        fits(Load::of_media(&out), Load::default())?;
    }
    Ok(out)
}

/// Runs a command with a deadline, feeding it `input`. Returns its status, at most `max` + 1 bytes of stdout and the
/// start of stderr.
fn collect(mut cmd: Command, input: &[u8], max: usize) -> Res<(ExitStatus, Vec<u8>, String)> {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = cmd.spawn().map_err(io(cmd.get_program().to_string_lossy()))?;
    let (mut stdin, stdout, mut stderr) =
        (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    std::thread::scope(|scope| {
        // A child that refuses the input early closes the pipe; its status tells the story.
        scope.spawn(move || stdin.write_all(input));
        let out = scope.spawn(move || {
            let mut bytes = vec![];
            stdout.take(max as u64 + 1).read_to_end(&mut bytes).map(|_| bytes)
        });
        let errors = scope.spawn(move || {
            let mut head = vec![];
            let _ = stderr.by_ref().take(2048).read_to_end(&mut head);
            let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            String::from_utf8_lossy(&head).into_owned()
        });
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(io("wait"))? {
                break Some(status);
            }
            if started.elapsed() >= PER_FILE {
                if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
                    let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
                }
                child.wait().map_err(io("wait"))?;
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let out = out.join().expect("reader thread").map_err(io("đọc đầu ra"))?;
        let errors = errors.join().expect("reader thread");
        match status {
            Some(status) => Ok((status, out, errors)),
            None => err("LIMIT", "xử lý quá 20 giây, đã dừng"),
        }
    })
}

/// Hands one file to `ntl attach-worker` inside bubblewrap and takes back what it re-encoded.
fn sandboxed(mode: &str, name: &str, bytes: &[u8]) -> Res<Vec<(Part, Vec<u8>)>> {
    if !Path::new("/usr/bin/bwrap").exists() {
        return err("NO_SANDBOX", "thiếu bubblewrap, không giải mã tệp ngoài sandbox. Cài gói bubblewrap");
    }
    let exe = std::env::current_exe().map_err(io("current_exe"))?;
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.args(["--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--cap-drop", "ALL"]);
    cmd.args(["--ro-bind", "/usr", "/usr"]);
    for dir in ["bin", "sbin", "lib", "lib64"] {
        let host = Path::new("/").join(dir);
        if let Ok(target) = fs::read_link(&host) {
            cmd.arg("--symlink").arg(target).arg(host);
        } else if host.exists() {
            cmd.arg("--ro-bind").arg(&host).arg(&host);
        }
    }
    // Fonts are for PDFs that do not embed their own.
    for path in ["/etc/ld.so.cache", "/etc/alternatives", "/etc/fonts", "/var/cache/fontconfig"] {
        cmd.args(["--ro-bind-try", path, path]);
    }
    cmd.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--chdir", "/tmp"]);
    cmd.arg("--ro-bind").arg(&exe).arg("/app");
    cmd.args(["--setenv", "HOME", "/tmp", "--setenv", "LANG", "C.UTF-8", "--", "/usr/bin/prlimit"]);
    cmd.args(["--as=1073741824", "--cpu=20", "--fsize=268435456", "--core=0", "--", "/app", "attach-worker", mode]);
    let (status, out, errors) = collect(cmd, bytes, MAX_REPLY).map_err(|mut e| {
        e.message = format!("{name}: {}", e.message);
        e
    })?;
    if !status.success() && errors.starts_with("bwrap: ") {
        return err("NO_SANDBOX", format!("bubblewrap không dựng được sandbox: {}", clip(&errors, 300)));
    }
    let broken = || NtlError {
        code: "LIMIT",
        message: format!("{name}: không xử lý được, tệp hỏng hoặc cần quá nhiều bộ nhớ hay CPU"),
    };
    if !status.success() || out.len() > MAX_REPLY {
        return Err(broken());
    }
    let split = out.iter().position(|b| *b == b'\n').ok_or_else(broken)?;
    let reply: Reply = serde_json::from_slice(&out[..split]).map_err(|_| broken())?;
    if let Some((code, message)) = reply.error {
        let code = ["BAD_FILE", "LIMIT", "PDF_ENCRYPTED"].into_iter().find(|c| *c == code).unwrap_or("BAD_FILE");
        return err(code, format!("{name}: {message}"));
    }
    let mut rest = &out[split + 1..];
    reply
        .parts
        .into_iter()
        .map(|part| {
            let (data, tail) = rest.split_at_checked(part.len).ok_or_else(broken)?;
            rest = tail;
            Ok((part, data.to_vec()))
        })
        .collect()
}

/// `ntl attach-worker image|pdf`: the file on stdin, one JSON header line and the blobs on stdout. Only ever started
/// inside the sandbox of `sandboxed`.
pub fn worker(mode: &str) -> ExitCode {
    let mut bytes = vec![];
    if std::io::stdin().lock().take(MAX_FILE as u64).read_to_end(&mut bytes).is_err() {
        return ExitCode::FAILURE;
    }
    let done = match mode {
        "pdf" => render_pdf(&bytes),
        "image" => render_image(&bytes).map(|one| vec![one]),
        _ => pdf_view_worker(mode, &bytes).map(|one| vec![one]),
    };
    let (error, parts, blobs) = match done {
        Ok(items) => {
            let (parts, blobs): (Vec<_>, Vec<_>) = items.into_iter().unzip();
            (None, parts, blobs)
        }
        Err(e) => (Some((e.code.to_string(), e.message)), vec![], vec![]),
    };
    let mut out = std::io::stdout().lock();
    let written = serde_json::to_writer(&mut out, &Reply { error, parts })
        .map_err(std::io::Error::from)
        .and_then(|()| out.write_all(b"\n"))
        .and_then(|()| blobs.iter().try_for_each(|b| out.write_all(b)))
        .and_then(|()| out.flush());
    if written.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn damaged(e: ImageError) -> NtlError {
    match e {
        ImageError::Limits(_) => {
            NtlError { code: "LIMIT", message: "ảnh quá lớn để giải mã (hơn 40 megapixel)".into() }
        }
        e => NtlError { code: "BAD_FILE", message: format!("ảnh hỏng hoặc bị cắt cụt ({e})") },
    }
}

/// The decoder fills a cut-off JPEG with grey instead of failing, so look for the end marker after the first scan.
/// Walking the segments skips the thumbnail in EXIF, which carries an end marker of its own.
fn jpeg_complete(bytes: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xff, marker, a, b]) = bytes.get(at..at + 4) {
        match marker {
            0xff => at += 1,
            0xda => return bytes[at..].windows(2).any(|w| w == [0xff, 0xd9]),
            _ => at += 2 + usize::from(u16::from_be_bytes([a, b])),
        }
    }
    false
}

fn render_image(bytes: &[u8]) -> Res<(Part, Vec<u8>)> {
    let format = image::guess_format(bytes).map_err(damaged)?;
    let whole = match format {
        ImageFormat::Jpeg => jpeg_complete(bytes),
        ImageFormat::WebP => {
            bytes.get(4..8).is_some_and(|n| u32::from_le_bytes(n.try_into().expect("four")) as usize <= bytes.len() - 8)
        }
        _ => true,
    };
    if !whole {
        return err("BAD_FILE", "ảnh hỏng hoặc bị cắt cụt");
    }
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format).into_decoder().map_err(damaged)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return err("LIMIT", format!("ảnh {width}×{height} lớn hơn 40 megapixel. Thu nhỏ rồi thử lại"));
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(damaged)?;
    let mut note = String::new();
    // Shrink before turning: the box is square, and the turned copy is then small.
    if width.max(height) > MAX_SIDE {
        picture = picture.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3);
        note = format!("thu nhỏ từ {width}×{height}");
    }
    picture.apply_orientation(orientation);
    let (mime, width, height, data) = encode(picture, format == ImageFormat::Jpeg)?;
    Ok((Part { kind: Kind::Image, mime: mime.into(), width, height, len: data.len(), note, page: None }, data))
}

/// PNG for screenshots and line art while it stays small, otherwise JPEG. A JPEG source is a photo already.
fn encode(picture: DynamicImage, photo: bool) -> Res<(&'static str, u32, u32, Vec<u8>)> {
    let color = picture.color();
    let mut picture = match (color.has_alpha(), color.has_color()) {
        (true, _) => DynamicImage::ImageRgba8(picture.into_rgba8()),
        (false, true) => DynamicImage::ImageRgb8(picture.into_rgb8()),
        (false, false) => DynamicImage::ImageLuma8(picture.into_luma8()),
    };
    if !photo {
        let mut png = Cursor::new(vec![]);
        picture.write_to(&mut png, ImageFormat::Png).map_err(damaged)?;
        if png.get_ref().len() <= KEEP_PNG {
            return Ok(("image/png", picture.width(), picture.height(), png.into_inner()));
        }
    }
    // JPEG has no transparency; lay it on white, as a viewer would, rather than on whatever colour hides underneath.
    if picture.color().has_alpha() {
        let mut rgba = picture.into_rgba8();
        for pixel in rgba.pixels_mut() {
            let alpha = u32::from(pixel[3]);
            for c in 0..3 {
                pixel[c] = ((u32::from(pixel[c]) * alpha + 255 * (255 - alpha)) / 255) as u8;
            }
        }
        picture = DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).into_rgb8());
    }
    loop {
        for quality in [85, 70, 55] {
            let mut jpeg = vec![];
            picture.write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, quality)).map_err(damaged)?;
            if jpeg.len() <= MAX_IMAGE {
                return Ok(("image/jpeg", picture.width(), picture.height(), jpeg));
            }
        }
        picture = picture.resize(picture.width() * 3 / 4, picture.height() * 3 / 4, FilterType::Lanczos3);
    }
}

/// One poppler tool on the copy in the sandbox's /tmp. None of them runs a document's JavaScript.
fn poppler(tool: &str, args: &[&str], max: usize) -> Res<(Vec<u8>, bool)> {
    let mut cmd = Command::new(tool);
    cmd.args(args);
    let (status, mut out, errors) = collect(cmd, &[], max)?;
    if out.len() > max {
        // A bounded prefix is useful only to text extraction. Other callers reject the truncated result.
        out.truncate(max);
        Ok((out, true))
    } else if status.success() {
        Ok((out, false))
    } else if errors.contains("Incorrect password") {
        err("PDF_ENCRYPTED", "PDF được mã hóa. Bỏ mật khẩu rồi thử lại")
    } else {
        err("BAD_FILE", "PDF hỏng hoặc quá lớn, không đọc được")
    }
}

fn pdf_picture(bytes: &[u8]) -> Res<DynamicImage> {
    let decoder =
        ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(io("trang PDF"))?.into_decoder().map_err(damaged)?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || width.max(height) > PDF_SIDE {
        return err("LIMIT", "trang PDF vượt giới hạn kích thước ảnh");
    }
    DynamicImage::from_decoder(decoder).map_err(damaged)
}

fn pdf_view_worker(mode: &str, bytes: &[u8]) -> Res<(Part, Vec<u8>)> {
    let region = if mode == "pdf-view" {
        None
    } else if let Some(coords) = mode.strip_prefix("pdf-view:")
        && let [Ok(x), Ok(y), Ok(width), Ok(height)] = coords.split(':').map(str::parse).collect::<Vec<_>>()[..]
        && (Region { x, y, width, height }).valid()
    {
        Some(Region { x, y, width, height })
    } else {
        return err("BAD_FILE", "vùng PDF không hợp lệ");
    };
    let mut page = pdf_picture(bytes)?;
    if let Some(r) = region {
        let (w, h) = (page.width(), page.height());
        let (x, y) = (r.x * w / 1000, r.y * h / 1000);
        let (right, bottom) = (((r.x + r.width) * w).div_ceil(1000), ((r.y + r.height) * h).div_ceil(1000));
        page = page.crop_imm(x, y, right - x, bottom - y);
    } else if page.width().max(page.height()) > MAX_SIDE {
        page = page.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3);
    }
    let (mime, width, height, data) = encode(page, false)?;
    Ok((Part { kind: Kind::PdfPage, mime: mime.into(), width, height, len: data.len(), note: String::new(), page: None }, data))
}

fn render_pdf(bytes: &[u8]) -> Res<Vec<(Part, Vec<u8>)>> {
    let [info, to_ppm, to_text] = PDF_TOOLS;
    let file = "/tmp/in.pdf";
    fs::write(file, bytes).map_err(io(file))?;
    let (about, truncated) = poppler(info, &[file], 64 * 1024)?;
    if truncated {
        return err("LIMIT", "thông tin PDF quá lớn");
    }
    let about = String::from_utf8_lossy(&about);
    let field = |key: &str| about.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
    if field("Encrypted:").is_some_and(|v| v.starts_with("yes")) {
        return err("PDF_ENCRYPTED", "PDF được mã hóa. Bỏ mật khẩu và giới hạn quyền rồi thử lại");
    }
    let Some(pages @ 1..) = field("Pages:").and_then(|v| v.parse::<usize>().ok()) else {
        return err("BAD_FILE", "PDF hỏng hoặc không có trang nào");
    };
    if pages > MAX_PAGES {
        return err("LIMIT", format!("PDF có {pages} trang, tối đa {MAX_PAGES}. Tách lấy các trang cần gửi"));
    }

    let side = PDF_SIDE.to_string();
    let mut out = Vec::with_capacity(pages + 1);
    for number in 1..=pages {
        let n = number.to_string();
        // Poppler bounds the canvas before allocating it. Render a single known page to stdout, not an unbounded set of files.
        let (png, truncated) = poppler(
            to_ppm,
            &["-f", &n, "-l", &n, "-singlefile", "-scale-to", &side, "-cropbox", "-png", file],
            MAX_POPPLER_PAGE,
        )?;
        if truncated {
            return err("LIMIT", "ảnh trang PDF quá lớn");
        }
        let (mime, width, height, data) = encode(pdf_picture(&png)?, false)?;
        out.push((
            Part {
                kind: Kind::PdfPage,
                mime: mime.into(),
                width,
                height,
                len: data.len(),
                note: format!("trang {number}/{pages}"),
                page: Some(Page { number, total: pages }),
            },
            data,
        ));
    }

    let (text, truncated) = poppler(to_text, &["-cropbox", "-layout", file, "-"], MAX_TEXT - 100)?;
    // A scan has no text, only a form feed for every page.
    if text.iter().any(|b| !b.is_ascii_whitespace()) {
        let text = String::from_utf8_lossy(&text);
        let text = clip(&text, MAX_TEXT - 100).into_bytes();
        let note = if truncated { "lớp chữ đã được cắt bớt".into() } else { String::new() };
        out.push((
            Part { kind: Kind::PdfText, mime: "text/plain".into(), width: 0, height: 0, len: text.len(), note, page: None },
            text,
        ));
    }
    Ok(out)
}

/// What is kept beside each stored blob.
#[derive(Serialize, Deserialize)]
struct Meta {
    id: String,
    name: String,
    kind: Kind,
    mime: String,
    width: u32,
    height: u32,
    bytes: usize,
    source_sha256: String,
    #[serde(default)]
    payload_sha256: Option<String>,
    #[serde(default)]
    page: Option<Page>,
    note: String,
    added: u64,
    order: u64,
    /// Absent in a tray an older ntl filled.
    #[serde(default)]
    input: Option<String>,
    #[serde(default)]
    source_bytes: Option<u64>,
    /// Whose sign-in it was chosen under.
    #[serde(default)]
    account_epoch: Option<String>,
    #[serde(default)]
    tray: bool,
    /// The mode that was selected when the user chose it. `None`: nobody said, as from the command line.
    #[serde(default)]
    mode: Option<WebMode>,
}

impl Meta {
    fn summary(&self) -> Value {
        json!({"id": self.id, "name": self.name, "kind": self.kind, "mime": self.mime, "width": self.width,
            "height": self.height, "bytes": self.bytes, "source_bytes": self.source_bytes, "input": self.input,
            "page": self.page.map(|p| p.number), "page_count": self.page.map(|p| p.total),
            "mode": self.mode, "from": if self.tray { "tray" } else { "direct" }})
    }
}

pub(crate) fn valid_id(id: &str) -> Res<()> {
    let hex = id.strip_prefix("att_").unwrap_or("");
    if hex.len() == 12 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        err("SCHEMA", "id tệp đính kèm không hợp lệ (dạng att_ và 12 ký tự hex)")
    }
}

/// Stored entries, oldest first. Anything unreadable or oddly named is not an entry.
fn entries(dir: &Path) -> Vec<Meta> {
    let mut all: Vec<Meta> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let path = e.ok()?.path();
            let id = path.file_name()?.to_str()?.strip_suffix(".json")?;
            valid_id(id).ok()?;
            let meta: Meta = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            (meta.id == id).then_some(meta)
        })
        .collect();
    all.sort_by_key(|m| m.order);
    all
}

/// Whether nothing of it is left.
fn discard(dir: &Path, id: &str) -> bool {
    let gone = |ext: &str| {
        let removed = fs::remove_file(dir.join(format!("{id}.{ext}")));
        removed.map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |()| true)
    };
    ["json", "bin"].map(gone) == [true, true]
}

/// Keeps `media` in `dir`, readable by this user only. Returns one summary per item, in order. All or nothing.
pub fn store(paths: &Paths, dir: &Path, media: &[Media]) -> Res<Vec<Value>> {
    store_for(paths, dir, media, None)
}

fn store_for(paths: &Paths, dir: &Path, media: &[Media], mode: Option<WebMode>) -> Res<Vec<Value>> {
    if media.is_empty() {
        return Ok(vec![]);
    }
    private_dir(dir)?;
    let first = entries(dir).last().map_or(0, |m| m.order + 1);
    let epoch = evidence::epoch(paths);
    let kept = media
        .iter()
        .zip(first..)
        .map(|(m, order)| {
            let meta = Meta {
                id: m.id.clone(),
                name: m.name.clone(),
                kind: m.kind,
                mime: m.mime.clone(),
                width: m.width,
                height: m.height,
                bytes: m.bytes.len(),
                source_sha256: m.source_sha256.clone(),
                payload_sha256: Some(sha256(&m.bytes)),
                page: m.page,
                note: m.note.clone(),
                added: now(),
                order,
                input: Some(m.input.clone()),
                source_bytes: Some(m.source_bytes),
                account_epoch: Some(epoch.clone()),
                tray: m.tray,
                mode,
            };
            atomic_write(&dir.join(format!("{}.bin", meta.id)), &m.bytes, 0o600)?;
            broken("store")?;
            let json = serde_json::to_vec(&meta).expect("serializable");
            atomic_write(&dir.join(format!("{}.json", meta.id)), &json, 0o600)?;
            fault("half-stored");
            Ok(meta.summary())
        })
        .collect::<Res<Vec<_>>>()
        .and_then(|kept| sync_dir(dir).map(|()| kept));
    if kept.is_err() {
        for m in media {
            discard(dir, &m.id);
        }
    }
    kept
}

fn load(dir: &Path, meta: &Meta) -> Res<Vec<u8>> {
    let path = dir.join(format!("{}.bin", meta.id));
    let cap = if meta.kind.is_text() { MAX_TEXT } else { MAX_IMAGE };
    if meta.bytes > cap {
        return err("LIMIT", "kích thước tệp đính kèm đã lưu vượt giới hạn");
    }
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let file = OpenOptions::new().read(true).custom_flags(flags.bits() as i32).open(&path).map_err(io(path.display()))?;
    let mut bytes = Vec::new();
    if file.metadata().map_err(io(path.display()))?.is_file() {
        file.take(meta.bytes as u64 + 1).read_to_end(&mut bytes).map_err(io(path.display()))?;
        if bytes.len() == meta.bytes && meta.payload_sha256.as_ref().is_none_or(|hash| sha256(&bytes) == *hash) {
            return Ok(bytes);
        }
    }
    err("IO", format!("{}: nội dung tệp đính kèm đã lưu bị thay đổi. Chọn lại tệp này", meta.id))
}

pub(crate) struct View {
    pub about: Value,
    pub image: Option<(String, String)>,
    /// For local evidence, never contains the file name or payload.
    pub receipt: Value,
}

/// The summary plus `note`; text comes back as `text` inside it, images as (mime, base64).
pub(crate) fn view(dir: &Path, id: &str, region: Option<Region>) -> Res<View> {
    valid_id(id)?;
    if region.is_some_and(|r| !r.valid()) {
        return err("SCHEMA", "vùng PDF không hợp lệ; x, y, width, height tính theo phần nghìn và phải nằm trọn trong trang");
    }
    let Some(meta) = entries(dir).into_iter().find(|m| m.id == id) else {
        return err("NOT_FOUND", format!("không có tệp đính kèm {id}. Đính kèm lại nếu cần"));
    };
    if region.is_some() && meta.kind != Kind::PdfPage {
        return err("SCHEMA", "chỉ có thể chọn vùng trên ảnh trang PDF");
    }
    let mut about = meta.summary();
    about["note"] = json!(meta.note);
    let stored = load(dir, &meta)?;
    let (bytes, mime, width, height) = if meta.kind == Kind::PdfPage && meta.page.is_some() {
        let mode = region.map(|r| format!("pdf-view:{}:{}:{}:{}", r.x, r.y, r.width, r.height));
        let mut parts = sandboxed(mode.as_deref().unwrap_or("pdf-view"), id, &stored)?;
        let (part, data) =
            parts.pop().ok_or_else(|| NtlError { code: "BAD_FILE", message: "không dựng được ảnh trang".into() })?;
        (data, part.mime, part.width, part.height)
    } else {
        if region.is_some() {
            return err("TRAY_OLD", "trang PDF từ bản cũ không hỗ trợ chọn vùng. Đính kèm lại nếu cần");
        }
        (stored, meta.mime, meta.width, meta.height)
    };
    let receipt = json!({
        "id": id, "kind": meta.kind, "page": about["page"], "page_count": about["page_count"], "region": region,
        "sha256": sha256(&bytes), "source_sha256": meta.source_sha256, "bytes": bytes.len(), "width": width, "height": height,
        "mime": mime,
    });
    about["width"] = json!(width);
    about["height"] = json!(height);
    about["mime"] = json!(mime);
    about["bytes"] = json!(bytes.len());
    about["region"] = json!(region);
    let image = if meta.kind.is_text() {
        about["text"] = json!(String::from_utf8_lossy(&bytes));
        None
    } else {
        Some((mime, STANDARD.encode(bytes)))
    };
    Ok(View { about, image, receipt })
}

/// Removes what `store` put in `dir`, and the directory when nothing else is in it.
pub fn clear(dir: &Path) {
    for meta in entries(dir) {
        discard(dir, &meta.id);
    }
    let _ = fs::remove_dir(dir);
}

fn valid_session(session: &str) -> Res<()> {
    if (1..=80).contains(&session.len()) && session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        Ok(())
    } else {
        err("SCHEMA", "session không hợp lệ: 1 đến 80 ký tự A-Z a-z 0-9 _ -")
    }
}

fn expired(meta: &Meta) -> bool {
    now() >= meta.added.saturating_add(TRAY_TTL)
}

/// The tray of one session, locked.
struct Tray {
    _lock: File,
    dir: PathBuf,
    /// Entries on their way into a turn that is being made right now.
    leaving: BTreeSet<String>,
    /// Entries nobody can tell about: they may have gone with an earlier request.
    unclear: BTreeSet<String>,
}

impl Tray {
    /// What the next request would take.
    fn free(&self) -> Vec<Meta> {
        let taken = |id: &str| self.leaving.contains(id) || self.unclear.contains(id);
        entries(&self.dir).into_iter().filter(|m| !taken(&m.id)).collect()
    }
}

/// Opens a tray after finishing what a crash may have left of a handover, and after every session's expired entries are
/// gone, so an abandoned terminal does not keep the user's screenshots on disk.
fn tray(paths: &Paths, session: &str) -> Res<Tray> {
    valid_session(session)?;
    let locks = paths.state.join("locks");
    private_dir(&locks)?;
    let path = locks.join("attach.lock");
    let lock = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    lock.lock().map_err(io(path.display()))?;
    let root = paths.state.join("attach");
    private_dir(&root)?;
    let (mut leaving, mut unclear) = (BTreeSet::new(), BTreeSet::new());
    for (link_id, handover, fate) in relay::handovers(paths) {
        match fate {
            // Another process, or this one, is between the turn and this very step.
            Fate::Committed => {
                let known = |id: &&String| valid_id(id).is_ok() && valid_session(&handover.session).is_ok();
                let dir = root.join(&handover.session);
                let stuck: Vec<_> = handover.items.iter().filter(known).filter(|id| !discard(&dir, id)).cloned().collect();
                // They went with their request. As long as they cannot be removed, the note keeps them out of the next one.
                if stuck.is_empty() {
                    relay::end_handover(paths, &link_id);
                }
                leaving.extend(stuck);
            }
            Fate::Pending => leaving.extend(handover.items),
            Fate::Unknown => {
                let dir = root.join(&handover.session);
                let left = |id: &String| valid_id(id).is_ok() && dir.join(format!("{id}.json")).exists();
                if valid_session(&handover.session).is_ok() && handover.items.iter().any(left) {
                    unclear.extend(handover.items);
                } else {
                    relay::end_handover(paths, &link_id);
                }
            }
            // Its task is for `web_host` to close, which knows the project.
            Fate::Dropped => {}
        }
    }
    for other in fs::read_dir(&root).map_err(io(root.display()))?.filter_map(Result::ok) {
        let dir = other.path();
        let all = entries(&dir);
        for meta in all.iter().filter(|m| expired(m) && !leaving.contains(&m.id)) {
            discard(&dir, &meta.id);
        }
        // What a crash left half written has no entry. Everything here is written under the lock held above.
        for file in fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()) {
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            // An entry that is there and cannot be read just now is not half written.
            if !all.iter().any(|m| m.id == stem) && !dir.join(format!("{stem}.json")).exists() {
                let _ = fs::remove_file(file);
            }
        }
        // Fails while anything is still inside.
        let _ = fs::remove_dir(&dir);
    }
    Ok(Tray { _lock: lock, dir: root.join(session), leaving, unclear })
}

fn listing(tray: &Tray) -> Vec<Value> {
    entries(&tray.dir)
        .iter()
        .map(|m| {
            let mut value = m.summary();
            value["expires_in_s"] = json!((m.added + TRAY_TTL).saturating_sub(now()));
            value["state"] = json!(if tray.leaving.contains(&m.id) {
                "SENDING"
            } else if tray.unclear.contains(&m.id) {
                "UNCLEAR"
            } else {
                "READY"
            });
            value
        })
        .collect()
}

/// Checks and prepares the files now, so the user hears about a refusal at once and refused content is never stored.
pub fn tray_add(paths: &Paths, session: &str, inputs: Vec<Input>, mode: Option<WebMode>) -> Res<Vec<Value>> {
    valid_session(session)?;
    let mut media = prepare(inputs)?;
    media.iter_mut().for_each(|m| m.tray = true);
    let tray = tray(paths, session)?;
    let free = tray.free();
    known(paths, &free)?;
    fits(Load::default(), Load::of(free.iter().map(count).chain(media.iter().map(counted))))?;
    store_for(paths, &tray.dir, &media, mode)
}

/// The user looked at the tray and wants all of it to go to this mode. Returns how many files that changed.
fn tray_use(paths: &Paths, session: &str, mode: WebMode) -> Res<usize> {
    let tray = tray(paths, session)?;
    let mut changed = 0;
    for mut meta in tray.free().into_iter().filter(|m| m.mode != Some(mode)) {
        meta.mode = Some(mode);
        let json = serde_json::to_vec(&meta).expect("serializable");
        atomic_write(&tray.dir.join(format!("{}.json", meta.id)), &json, 0o600)?;
        changed += 1;
    }
    Ok(changed)
}

/// Files chosen while the other mode was selected do not follow the user into this one unasked: it is another chat.
fn meant_for(held: &[Meta], mode: WebMode) -> Res<()> {
    let names: Vec<&str> = held.iter().filter(|m| m.mode.is_some_and(|m| m != mode)).map(|m| m.name.as_str()).collect();
    if names.is_empty() {
        return Ok(());
    }
    let name = mode.name();
    err(
        "TRAY_MODE",
        format!(
            "khay có {} tệp bạn chọn khi đang ở chế độ kia: {}. Yêu cầu này đi tới {name}. Chưa gửi gì, khay còn nguyên. Gửi chúng cho {name}: \
             /ntl-files use, rồi gửi lại yêu cầu. Không gửi: /ntl-files remove all",
            names.len(),
            names.join(", ")
        ),
    )
}

pub fn tray_list(paths: &Paths, session: &str) -> Res<Vec<Value>> {
    Ok(listing(&tray(paths, session)?))
}

/// Refuses entries that cannot be judged: from an ntl that did not note their size, or from another sign-in.
fn known(paths: &Paths, held: &[Meta]) -> Res<()> {
    let epoch = evidence::epoch(paths);
    let ids = |odd: &dyn Fn(&&Meta) -> bool| held.iter().filter(odd).map(|m| m.id.as_str()).collect::<Vec<_>>().join(", ");
    let old = ids(&|m| m.source_bytes.is_none() || m.input.is_none() || (m.kind == Kind::PdfPage && m.page.is_none()));
    if !old.is_empty() {
        return err(
            "TRAY_OLD",
            format!(
                "khay có tệp do bản ntl cũ lưu, thiếu kích thước gốc hoặc số trang: {old}. Chưa gửi gì. Chọn lại tệp đó, rồi bỏ bản cũ: /ntl-files remove <id>"
            ),
        );
    }
    let other = ids(&|m| m.account_epoch.as_deref() != Some(&epoch));
    if !other.is_empty() {
        return err(
            "TRAY_ACCOUNT",
            format!(
                "khay có tệp chọn trước khi đăng nhập thay đổi: {other}. Chưa gửi gì. Chọn lại, hoặc bỏ: /ntl-files remove <id>"
            ),
        );
    }
    Ok(())
}

/// `id` is one entry or `all`. Returns how many were removed.
pub fn tray_remove(paths: &Paths, session: &str, id: &str) -> Res<usize> {
    if id != "all" {
        valid_id(id)?;
    }
    let tray = tray(paths, session)?;
    if tray.leaving.contains(id) {
        return err("BUSY", format!("{id} đang được gửi cùng một yêu cầu. Muốn dừng thì hủy yêu cầu đó"));
    }
    let gone: Vec<Meta> =
        entries(&tray.dir).into_iter().filter(|m| (id == "all" || m.id == id) && !tray.leaving.contains(&m.id)).collect();
    if gone.is_empty() && id != "all" {
        return err("NOT_FOUND", format!("khay không có {id}. Xem: ntl attach --session ID list"));
    }
    for meta in &gone {
        discard(&tray.dir, &meta.id);
    }
    let _ = fs::remove_dir(&tray.dir);
    Ok(gone.len())
}

/// Sets the tray's files aside for one turn, in the order they were added, once they and `direct` fit together. They stay
/// in the tray until that turn exists, and `finish` lets go of them then. When it never comes to be, ending the handover
/// is all it takes to give them back.
/// The caller holds the link, so no other request of it can be doing the same.
pub fn reserve(paths: &Paths, link: &Link, turn_id: &str, direct: &[Media]) -> Res<Vec<Media>> {
    // A note of this very link that names no turn is from a process that died: nobody else can be writing one now.
    if relay::handover(paths, &link.link_id).is_some_and(|(_, fate)| fate != Fate::Committed) {
        relay::end_handover(paths, &link.link_id);
    }
    let tray = tray(paths, &link.session)?;
    let free = tray.free();
    known(paths, &free)?;
    meant_for(&free, link.mode)?;
    fits(Load::of_media(direct), Load::of(free.iter().map(count)))?;
    broken("reserve")?;
    relay::hand_over(paths, link, turn_id, free.iter().map(|m| m.id.clone()).collect(), None)?;
    let dir = &tray.dir;
    let media = free
        .into_iter()
        .map(|meta| {
            let bytes = load(dir, &meta)?;
            Ok(Media {
                id: meta.id,
                input: meta.input.expect("checked by `known`"),
                source_bytes: meta.source_bytes.expect("checked by `known`"),
                tray: true,
                name: meta.name,
                kind: meta.kind,
                mime: meta.mime,
                bytes,
                width: meta.width,
                height: meta.height,
                source_sha256: meta.source_sha256,
                page: meta.page,
                note: meta.note,
            })
        })
        .collect::<Res<Vec<_>>>();
    if media.is_err() {
        relay::end_handover(paths, &link.link_id);
    }
    media
}

/// The turn exists, so the tray lets go of what went with it. Opening the tray does just that.
pub fn finish(paths: &Paths, session: &str) -> Res<()> {
    tray(paths, session).map(|_| ())
}

fn count(meta: &Meta) -> (&str, u64, u64, bool) {
    let input = meta.input.as_deref().unwrap_or(&meta.id);
    (input, meta.source_bytes.unwrap_or(0), meta.bytes as u64, meta.kind == Kind::PdfPage)
}

fn counted(media: &Media) -> (&str, u64, u64, bool) {
    (&media.input, media.source_bytes, media.bytes.len() as u64, media.kind == Kind::PdfPage)
}

/// One line per file for the user, in the order ChatGPT is told about them. `files` are summaries of `store`.
pub fn listed(files: &[Value]) -> String {
    let line = |(i, f): (usize, &Value)| {
        let kind = match f["kind"].as_str() {
            Some("image") => format!("ảnh {}x{}", f["width"], f["height"]),
            Some("pdf_page") => "trang PDF".into(),
            Some("pdf_text") => "chữ trong PDF".into(),
            _ => "tệp chữ".into(),
        };
        let from = if f["from"] == "tray" { "từ khay" } else { "gửi trực tiếp" };
        let state = match f["state"].as_str() {
            Some("SENDING") => ", ĐANG GỬI",
            Some("UNCLEAR") => ", CHƯA RÕ đã gửi hay chưa: bỏ đi hoặc chọn lại",
            _ => "",
        };
        let id = f["state"].as_str().and(f["id"].as_str()).map_or_else(String::new, |id| format!("  [{id}]"));
        let mode = f["state"].as_str().and(f["mode"].as_str()).map_or_else(String::new, |mode| format!(", cho {mode}"));
        let (name, bytes) = (f["name"].as_str().unwrap_or(""), size(f["bytes"].as_u64().unwrap_or(0)));
        format!("{}. {name} ({kind}, {bytes}, {from}{mode}{state}){id}", i + 1)
    };
    files.iter().enumerate().map(line).collect::<Vec<_>>().join("\n")
}

/// Reads the X11 clipboard, and only when the user asks.
pub fn from_clipboard() -> Res<Input> {
    let xclip = |target: &str, max: usize| {
        let mut cmd = Command::new("xclip");
        cmd.args(["-selection", "clipboard", "-t", target, "-o"]);
        match collect(cmd, &[], max) {
            Ok((status, out, _)) if status.success() => Ok(out),
            Err(e) if e.code == "LIMIT" => Err(e),
            _ => err("SCHEMA", "không đọc được clipboard. Cần xclip và phiên X11, hoặc dùng: ntl attach --session ID add <tệp>"),
        }
    };
    let targets = xclip("TARGETS", 64 * 1024)?;
    let targets = String::from_utf8_lossy(&targets);
    let Some((mime, ext)) = [("image/png", "png"), ("image/jpeg", "jpg"), ("image/webp", "webp")]
        .into_iter()
        .find(|(mime, _)| targets.lines().any(|t| t.trim() == *mime))
    else {
        return err("SCHEMA", "clipboard không có ảnh PNG, JPEG hay WebP. Chụp hoặc sao chép ảnh rồi thử lại");
    };
    let bytes = xclip(mime, MAX_FILE)?;
    if bytes.len() > MAX_FILE {
        return err("LIMIT", "ảnh trong clipboard lớn hơn 12 MiB");
    }
    Ok(Input { name: format!("clipboard.{ext}"), bytes })
}

/// A regular file of this user. A symlink in the last place is refused, so the name shown is the file that is read.
pub fn from_file(path: &Path) -> Res<Input> {
    let shown = path.display();
    let Some(name) = path.file_name() else {
        return err("PATH", format!("{shown}: không phải tệp"));
    };
    // Resolve the directories first, so a link into ~/.ssh is judged by where it really leads.
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let full = fs::canonicalize(parent).map_err(io(&shown))?.join(name);
    if policy::is_sensitive(&full.to_string_lossy()) {
        return err("POLICY", format!("{shown}: thuộc loại tệp hoặc thư mục nhạy cảm, ntl không gửi đi"));
    }
    // NONBLOCK: opening a FIFO must not hang before we can see what it is.
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let file = OpenOptions::new().read(true).custom_flags(flags.bits() as i32).open(&full).map_err(|e| {
        if fs::symlink_metadata(&full).is_ok_and(|m| m.is_symlink()) {
            NtlError {
                code: "PATH", message: format!("{shown}: là liên kết tượng trưng. Chỉ thẳng tới tệp thật")
            }
        } else {
            io(&shown)(e)
        }
    })?;
    let meta = file.metadata().map_err(io(&shown))?;
    if !meta.is_file() {
        return err("PATH", format!("{shown}: không phải tệp thường"));
    }
    if meta.uid() != rustix::process::getuid().as_raw() {
        return err("PATH", format!("{shown}: tệp không thuộc về bạn. Chép một bản của bạn rồi đính kèm bản đó"));
    }
    if meta.len() > MAX_FILE as u64 {
        return err("LIMIT", format!("{shown}: lớn hơn 12 MiB. Thu nhỏ hoặc cắt bớt rồi thử lại"));
    }
    let opened = fs::read_link(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&file))).map_err(io(&shown))?;
    if policy::is_sensitive(&opened.to_string_lossy()) {
        return err("POLICY", format!("{shown}: thuộc loại tệp hoặc thư mục nhạy cảm, ntl không gửi đi"));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    (&file).take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(io(&shown))?;
    if bytes.len() > MAX_FILE {
        return err("LIMIT", format!("{shown}: lớn hơn 12 MiB. Thu nhỏ hoặc cắt bớt rồi thử lại"));
    }
    let after = file.metadata().map_err(io(&shown))?;
    let identity = |m: &fs::Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec());
    if bytes.len() as u64 != meta.len()
        || identity(&meta) != identity(&after)
        || !fs::symlink_metadata(&full).is_ok_and(|m| identity(&m) == identity(&after))
    {
        return err("IO", format!("{shown}: tệp đã thay đổi trong lúc đọc. Chọn lại tệp này"));
    }
    Ok(Input { name: name.to_string_lossy().into_owned(), bytes })
}

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Thêm tệp vào khay của phiên: ảnh PNG, JPEG, WebP, PDF hoặc văn bản
    Add {
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
    },
    /// Thêm ảnh đang có trong clipboard
    Paste,
    /// Xem khay. Tệp tự hết hạn sau 1 giờ
    List,
    /// Bỏ một tệp, hoặc all để bỏ hết
    Remove { id: String },
    /// Gửi cả khay cho chế độ này, dù tệp được chọn khi đang ở chế độ kia
    Use { mode: WebMode },
}

/// `ntl attach`: `{session, items}`, plus `added` (ids) after add and paste, `removed` (count) after remove.
/// `dir` is where relative file names start.
/// `mode` is the one selected in OpenCode, when it is known.
pub fn run(paths: &Paths, dir: &Path, session: &str, command: Cmd, mode: Option<WebMode>) -> Res<Value> {
    valid_session(session)?;
    let add = |inputs| -> Res<Value> {
        let added = tray_add(paths, session, inputs, mode)?;
        Ok(json!({"added": added.iter().map(|a| &a["id"]).collect::<Vec<_>>()}))
    };
    let mut result = match command {
        Cmd::Add { files } => {
            // Before reading anything: eight files of 12 MiB is all we are willing to hold.
            fits(Load::default(), Load { files: files.len(), ..Load::default() })?;
            add(files.iter().map(|f| from_file(&dir.join(f))).collect::<Res<_>>()?)?
        }
        Cmd::Paste => add(vec![from_clipboard()?])?,
        Cmd::List => json!({}),
        Cmd::Remove { id } => json!({"removed": tray_remove(paths, session, &id)?}),
        Cmd::Use { mode } => json!({"moved": tray_use(paths, session, mode)?, "mode": mode}),
    };
    let items = tray_list(paths, session)?;
    result["session"] = json!(session);
    result["preview"] = json!(listed(&items));
    result["items"] = json!(items);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (PathBuf, Paths) {
        let dir = std::env::temp_dir().join(format!("ntl-attach-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let paths = Paths {
            config: dir.join("config"),
            state: dir.join("state"),
            cache: dir.join("cache"),
            data: dir.join("data"),
            opencode: dir.join("opencode"),
            home: dir.join("home"),
            profile: "default".into(),
        };
        (dir, paths)
    }

    #[test]
    fn a_name_cannot_disguise_itself_and_keeps_its_extension() {
        assert_eq!(base_name("/home/u/a\u{202e}gnp.exe\n"), "agnp.exe");
        assert_eq!(base_name("..\\..\\x.png"), "x.png");
        assert_eq!(base_name("/"), "tệp");
        let long = shorten(&format!("{}.png", "ă".repeat(200)), MAX_NAME);
        assert_eq!(long.chars().count(), MAX_NAME);
        assert!(long.ends_with(".png"));
    }

    #[test]
    fn direct_files_and_the_tray_share_one_budget_to_the_byte() {
        const MIB: u64 = 1024 * 1024;
        let load = |files: usize, bytes: u64| Load { files, bytes, kept: 1, pages: 0 };
        assert!(fits(load(4, 1), load(4, 1)).is_ok());
        for (a, b) in [(load(5, 1), load(4, 1)), (load(4, 1), load(5, 1)), (load(0, 0), load(9, 9))] {
            let e = fits(a, b).unwrap_err();
            assert_eq!(e.code, "LIMIT");
            assert!(e.message.contains("9 tệp"), "{}", e.message);
        }
        // Each side is far below the limit; only the sum tells. The files shrank to nothing on the way.
        for (a, b) in [(20 * MIB, 12 * MIB), (12 * MIB, 20 * MIB)] {
            assert!(fits(load(2, a), load(1, b)).is_ok());
            for (a, b) in [(a + 1, b), (a, b + 1)] {
                let e = fits(load(2, a), load(1, b)).unwrap_err();
                assert!(e.message.contains(&(32 * MIB + 1).to_string()), "says by how much: {}", e.message);
            }
        }
        assert!(fits(load(1, u64::MAX), load(1, 2)).is_err(), "a sum that wraps around would be tiny");
        assert!(fits(Load { files: usize::MAX, ..Load::default() }, load(1, 1)).is_err());
        let pages = |n| Load { pages: n, ..load(4, 1) };
        assert!(fits(pages(20), pages(20)).is_ok() && fits(pages(20), pages(21)).is_err());
        let kept = |n| Load { kept: n, ..load(1, 1) };
        assert!(fits(kept(16 * MIB), kept(16 * MIB)).is_ok() && fits(kept(16 * MIB), kept(16 * MIB + 1)).is_err());
    }

    #[test]
    fn a_file_counts_once_however_many_pages_it_has_and_every_time_it_is_chosen() {
        let pages = (0..3).map(|_| ("pdf", 100, 7, true));
        assert_eq!(Load::of(pages), Load { files: 1, bytes: 100, kept: 21, pages: 3 });
        let text = || Input { name: "a.txt".into(), bytes: b"xin".to_vec() };
        let twice = prepare(vec![text(), text()]).unwrap();
        assert_eq!(twice[0].source_sha256, twice[1].source_sha256);
        assert_eq!(Load::of_media(&twice), Load { files: 2, bytes: 6, kept: 6, pages: 0 });
    }

    #[test]
    fn a_reserved_tray_keeps_its_files_until_the_turn_exists_and_a_view_needs_a_real_id() {
        let (dir, paths) = scratch("take");
        let text = |name: &str, body: &str| Input { name: name.into(), bytes: body.into() };
        tray_add(&paths, "s1", vec![text("b.txt", "hai"), text("a.txt", "một")], None).unwrap();
        let added = tray_add(&paths, "s1", vec![text("c.txt", "ba")], None).unwrap();
        let held = paths.state.join("attach/s1");
        let found = view(&held, added[0]["id"].as_str().unwrap(), None).unwrap();
        assert_eq!((found.about["text"].as_str(), found.image), (Some("ba"), None));
        for bad in ["att_../../../etc", "att_0123456789AB", "../x"] {
            assert_eq!(view(&held, bad, None).err().unwrap().code, "SCHEMA");
        }
        let link = relay::link(&paths, "w", "s1", crate::config::WebMode::Auto).unwrap();
        let hold = relay::hold(&paths, &link.link_id).unwrap().unwrap();
        let taken = reserve(&paths, &link, "t1", &[]).unwrap();
        assert_eq!(taken.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["b.txt", "a.txt", "c.txt"]);
        let states = |paths: &Paths| -> Vec<String> {
            tray_list(paths, "s1").unwrap().iter().map(|i| i["state"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(states(&paths), ["SENDING"; 3], "still there, and spoken for");
        assert_eq!(tray_remove(&paths, "s1", &taken[0].id).unwrap_err().code, "BUSY");
        // The other mode of the same session finds nothing it could take a second time.
        let other = relay::link(&paths, "w", "s1", crate::config::WebMode::Think).unwrap();
        assert!(reserve(&paths, &other, "t2", &[]).unwrap().is_empty());
        relay::end_handover(&paths, &other.link_id);
        // Added while the others are leaving: belongs to the next request.
        let late = tray_add(&paths, "s1", vec![text("d.txt", "bốn")], None).unwrap();
        // The process dies before the turn exists. All is as before, in the same order.
        drop(hold);
        assert_eq!(states(&paths), ["READY"; 4]);
        // Once more, and this time the turn comes to be, but nobody lives to clear the tray.
        let hold = relay::hold(&paths, &link.link_id).unwrap().unwrap();
        tray_remove(&paths, "s1", late[0]["id"].as_str().unwrap()).unwrap();
        let ids: Vec<String> = reserve(&paths, &link, "t3", &[]).unwrap().into_iter().map(|m| m.id).collect();
        let late = tray_add(&paths, "s1", vec![text("e.txt", "năm")], None).unwrap();
        let new = relay::NewTurn { id: "t3".into(), key: "k", task_id: "x", files: vec![], message_sha256: "hash" };
        relay::queue(&paths, &link.link_id, new, |_| "tin".into()).unwrap();
        drop(hold);
        let left = tray_list(&paths, "s1").unwrap();
        assert_eq!(left.len(), 1, "exactly what went is gone: {left:?}");
        assert_eq!(left[0]["id"], late[0]["id"]);
        assert!(ids.iter().all(|id| !held.join(format!("{id}.bin")).exists()));
        assert_eq!(tray_list(&paths, "../s1").err().unwrap().code, "SCHEMA");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_whose_fate_nobody_knows_wait_for_the_user_and_old_ones_must_be_chosen_again() {
        let (dir, paths) = scratch("unclear");
        fs::create_dir_all(&paths.state).unwrap();
        let text = |name: &str| Input { name: name.into(), bytes: b"x".to_vec() };
        let link = relay::link(&paths, "w", "s1", crate::config::WebMode::Auto).unwrap();
        tray_add(&paths, "s1", vec![text("a.txt")], None).unwrap();
        reserve(&paths, &link, "t1", &[]).unwrap();
        // The account changes, so the link that could tell is no longer readable.
        evidence::account_changed(&paths).unwrap();
        assert_eq!(tray_list(&paths, "s1").unwrap()[0]["state"], "UNCLEAR");
        let link = relay::link(&paths, "w", "s1", crate::config::WebMode::Auto).unwrap();
        assert!(reserve(&paths, &link, "t2", &[]).unwrap().is_empty(), "never given to another request");
        relay::end_handover(&paths, &link.link_id);
        assert_eq!(tray_remove(&paths, "s1", "all").unwrap(), 1, "the user may decide");
        // Chosen under one sign-in, not sent under another.
        tray_add(&paths, "s2", vec![text("b.txt")], None).unwrap();
        evidence::account_changed(&paths).unwrap();
        let link = relay::link(&paths, "w", "s2", crate::config::WebMode::Auto).unwrap();
        assert_eq!(reserve(&paths, &link, "t3", &[]).err().unwrap().code, "TRAY_ACCOUNT");
        // As ntl 0.6.0 left it: no size of the original.
        let held = paths.state.join("attach/s3");
        private_dir(&held).unwrap();
        fs::write(held.join("att_0123456789ab.bin"), "x").unwrap();
        let meta = json!({"id": "att_0123456789ab", "name": "c.png", "kind": "text", "mime": "text/plain", "width": 0, "height": 0,
            "bytes": 1, "source_sha256": "", "note": "", "added": now(), "order": 0});
        fs::write(held.join("att_0123456789ab.json"), meta.to_string()).unwrap();
        let link = relay::link(&paths, "w", "s3", crate::config::WebMode::Auto).unwrap();
        assert_eq!(reserve(&paths, &link, "t4", &[]).err().unwrap().code, "TRAY_OLD");
        assert_eq!(tray_list(&paths, "s3").unwrap().len(), 1, "kept, not dropped");
        fs::remove_dir_all(dir).unwrap();
    }
}
