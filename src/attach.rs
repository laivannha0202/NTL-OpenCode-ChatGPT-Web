//! Images, PDFs and text files the user chose on purpose, made safe before ChatGPT may see them.
//!
//! Decoders are where a hostile file attacks, so images and PDFs are only ever parsed by a child of this binary inside
//! bubblewrap: no network, no home, bounded memory and time. What comes back is freshly encoded, so nothing hidden in
//! the original (EXIF, GPS, comments) can travel with it.
use crate::config::Paths;
use crate::policy;
use crate::util::{NtlError, Res, atomic_write, clip, err, io, now, private_dir, random_hex, sha256};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
const MAX_TEXT: usize = 256 * 1024;
const MAX_SIDE: u32 = 1568;
const KEEP_PNG: usize = 3 * 512 * 1024;
const MAX_IMAGE: usize = 2 * 1024 * 1024;
const MAX_NAME: usize = 80;
const PER_FILE: Duration = Duration::from_secs(20);
/// Ten page images, their text and the header fit many times over.
const MAX_REPLY: usize = 64 * 1024 * 1024;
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

pub struct Media {
    pub name: String,
    pub kind: Kind,
    pub mime: String,
    pub bytes: Vec<u8>,
    /// Zero for text.
    pub width: u32,
    pub height: u32,
    pub source_sha256: String,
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

/// Order of the result follows `inputs`; a PDF expands to its pages followed by its text. All or nothing.
pub fn prepare(_paths: &Paths, inputs: Vec<Input>) -> Res<Vec<Media>> {
    if inputs.len() > MAX_FILES {
        return err("LIMIT", format!("tối đa {MAX_FILES} tệp một lần, bạn chọn {}. Gửi thành nhiều đợt", inputs.len()));
    }
    let total: usize = inputs.iter().map(|i| i.bytes.len()).sum();
    if let Some(big) = inputs.iter().find(|i| i.bytes.len() > MAX_FILE) {
        return err("LIMIT", format!("{}: lớn hơn 12 MiB. Thu nhỏ hoặc cắt bớt rồi thử lại", base_name(&big.name)));
    }
    if total > MAX_TOTAL {
        return err("LIMIT", "tổng các tệp lớn hơn 32 MiB. Gửi thành nhiều đợt");
    }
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
        let media = |name: String, part: Part, bytes: Vec<u8>| Media {
            name,
            kind: part.kind,
            mime: part.mime,
            bytes,
            width: part.width,
            height: part.height,
            source_sha256: source.clone(),
            note: part.note,
        };
        match format {
            Format::Text => {
                let part = Part { kind: Kind::Text, mime: "text/plain".into(), width: 0, height: 0, len: 0, note: String::new() };
                out.push(media(name, part, bytes));
            }
            Format::Image => {
                for (part, data) in sandboxed("image", &name, &bytes)? {
                    out.push(media(name.clone(), part, data));
                }
            }
            Format::Pdf => {
                let parts = sandboxed("pdf", &name, &bytes)?;
                let pages = parts.len().saturating_sub(1);
                for (i, (mut part, mut data)) in parts.into_iter().enumerate() {
                    let title = if part.kind == Kind::PdfPage {
                        part.note = format!("trang {}/{pages}", i + 1);
                        let tail = format!(" (trang {})", i + 1);
                        shorten(&name, MAX_NAME - tail.chars().count()) + &tail
                    } else {
                        let text = String::from_utf8_lossy(&data);
                        if policy::has_secret(&text) {
                            return err("SECRET", format!("{name}: PDF có vẻ chứa khóa hoặc mật khẩu, ntl không gửi đi"));
                        }
                        if text.trim().is_empty() {
                            part.note = "PDF không có lớp chữ (có thể là bản quét)".into();
                        } else if text.len() > MAX_TEXT {
                            part.note = "chữ đã được cắt bớt".into();
                        }
                        data = clip(&text, MAX_TEXT - 100).into_bytes();
                        name.clone()
                    };
                    out.push(media(title, part, data));
                }
            }
        }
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
    let done = if mode == "pdf" { render_pdf(&bytes) } else { render_image(&bytes).map(|one| vec![one]) };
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
    Ok((Part { kind: Kind::Image, mime: mime.into(), width, height, len: data.len(), note }, data))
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
fn poppler(tool: &str, args: &[&str]) -> Res<Vec<u8>> {
    let out = Command::new(tool).args(args).stdin(Stdio::null()).output().map_err(io(tool))?;
    if out.status.success() {
        Ok(out.stdout)
    } else if String::from_utf8_lossy(&out.stderr).contains("Incorrect password") {
        err("PDF_ENCRYPTED", "PDF được mã hóa. Bỏ mật khẩu rồi thử lại")
    } else {
        err("BAD_FILE", "PDF hỏng hoặc quá lớn, không đọc được")
    }
}

fn render_pdf(bytes: &[u8]) -> Res<Vec<(Part, Vec<u8>)>> {
    let [info, to_ppm, to_text] = PDF_TOOLS;
    let file = "/tmp/in.pdf";
    fs::write(file, bytes).map_err(io(file))?;
    let about = String::from_utf8_lossy(&poppler(info, &[file])?).into_owned();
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
    poppler(to_ppm, &["-r", "110", "-png", file, "/tmp/page"])?;
    // Page numbers are zero padded to the same width, so names sort in page order.
    let mut images: Vec<PathBuf> = fs::read_dir("/tmp")
        .map_err(io("/tmp"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .collect();
    images.sort();
    if images.len() != pages {
        return err("BAD_FILE", "PDF hỏng, không dựng được đủ các trang");
    }
    let mut out = vec![];
    for image in images {
        let (mut part, data) = render_image(&fs::read(&image).map_err(io("trang PDF"))?)?;
        part.kind = Kind::PdfPage;
        out.push((part, data));
    }
    let text = poppler(to_text, &["-layout", file, "-"])?;
    let part = Part { kind: Kind::PdfText, mime: "text/plain".into(), width: 0, height: 0, len: text.len(), note: String::new() };
    out.push((part, text));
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
    note: String,
    added: u64,
    order: u64,
}

impl Meta {
    fn summary(&self) -> Value {
        json!({"id": self.id, "name": self.name, "kind": self.kind, "mime": self.mime, "width": self.width,
            "height": self.height, "bytes": self.bytes})
    }
}

fn valid_id(id: &str) -> Res<()> {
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

fn discard(dir: &Path, id: &str) {
    for ext in ["json", "bin"] {
        let _ = fs::remove_file(dir.join(format!("{id}.{ext}")));
    }
}

/// Keeps `media` in `dir`, readable by this user only. Returns one summary per item, in order.
pub fn store(dir: &Path, media: &[Media]) -> Res<Vec<Value>> {
    private_dir(dir)?;
    let first = entries(dir).last().map_or(0, |m| m.order + 1);
    media
        .iter()
        .zip(first..)
        .map(|(m, order)| {
            let meta = Meta {
                id: format!("att_{}", random_hex(6)?),
                name: m.name.clone(),
                kind: m.kind,
                mime: m.mime.clone(),
                width: m.width,
                height: m.height,
                bytes: m.bytes.len(),
                source_sha256: m.source_sha256.clone(),
                note: m.note.clone(),
                added: now(),
                order,
            };
            atomic_write(&dir.join(format!("{}.bin", meta.id)), &m.bytes, 0o600)?;
            let json = serde_json::to_vec(&meta).expect("serializable");
            atomic_write(&dir.join(format!("{}.json", meta.id)), &json, 0o600)?;
            Ok(meta.summary())
        })
        .collect()
}

fn load(dir: &Path, meta: &Meta) -> Res<Vec<u8>> {
    let path = dir.join(format!("{}.bin", meta.id));
    fs::read(&path).map_err(io(path.display()))
}

/// The summary plus `note`; text comes back as `text` inside it, images as (mime, base64).
pub fn view(dir: &Path, id: &str) -> Res<(Value, Option<(String, String)>)> {
    valid_id(id)?;
    let Some(meta) = entries(dir).into_iter().find(|m| m.id == id) else {
        return err("NOT_FOUND", format!("không có tệp đính kèm {id}. Đính kèm lại nếu cần"));
    };
    let bytes = load(dir, &meta)?;
    let mut value = meta.summary();
    value["note"] = json!(meta.note);
    if meta.kind.is_text() {
        value["text"] = json!(String::from_utf8_lossy(&bytes));
        Ok((value, None))
    } else {
        Ok((value, Some((meta.mime, STANDARD.encode(bytes)))))
    }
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

/// The tray of one session, locked, after every session's expired entries are gone, so an abandoned terminal does not
/// keep the user's screenshots on disk.
fn tray(paths: &Paths, session: &str) -> Res<(File, PathBuf)> {
    valid_session(session)?;
    let locks = paths.state.join("locks");
    private_dir(&locks)?;
    let path = locks.join("attach.lock");
    let lock = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&path).map_err(io(path.display()))?;
    lock.lock().map_err(io(path.display()))?;
    let root = paths.state.join("attach");
    private_dir(&root)?;
    for other in fs::read_dir(&root).map_err(io(root.display()))?.filter_map(Result::ok) {
        let dir = other.path();
        let all = entries(&dir);
        for meta in all.iter().filter(|m| expired(m)) {
            discard(&dir, &meta.id);
        }
        // Fails while anything is still inside.
        let _ = fs::remove_dir(&dir);
    }
    Ok((lock, root.join(session)))
}

fn listing(dir: &Path) -> Vec<Value> {
    entries(dir)
        .iter()
        .map(|m| {
            let mut value = m.summary();
            value["expires_in_s"] = json!((m.added + TRAY_TTL).saturating_sub(now()));
            value
        })
        .collect()
}

/// Checks and prepares the files now, so the user hears about a refusal at once and refused content is never stored.
pub fn tray_add(paths: &Paths, session: &str, inputs: Vec<Input>) -> Res<Vec<Value>> {
    valid_session(session)?;
    let media = prepare(paths, inputs)?;
    let (_lock, dir) = tray(paths, session)?;
    let held = entries(&dir);
    let mut sources: Vec<&str> =
        held.iter().map(|m| m.source_sha256.as_str()).chain(media.iter().map(|m| m.source_sha256.as_str())).collect();
    sources.sort_unstable();
    sources.dedup();
    let total = held.iter().map(|m| m.bytes).sum::<usize>() + media.iter().map(|m| m.bytes.len()).sum::<usize>();
    if sources.len() > MAX_FILES || total > MAX_TOTAL {
        return err("LIMIT", "khay đính kèm đầy (tối đa 8 tệp, 32 MiB). Bỏ bớt: ntl attach --session ID remove all");
    }
    store(&dir, &media)
}

pub fn tray_list(paths: &Paths, session: &str) -> Res<Vec<Value>> {
    let (_lock, dir) = tray(paths, session)?;
    Ok(listing(&dir))
}

/// `id` is one entry or `all`. Returns how many were removed.
pub fn tray_remove(paths: &Paths, session: &str, id: &str) -> Res<usize> {
    if id != "all" {
        valid_id(id)?;
    }
    let (_lock, dir) = tray(paths, session)?;
    let gone: Vec<Meta> = entries(&dir).into_iter().filter(|m| id == "all" || m.id == id).collect();
    if gone.is_empty() && id != "all" {
        return err("NOT_FOUND", format!("khay không có {id}. Xem: ntl attach --session ID list"));
    }
    for meta in &gone {
        discard(&dir, &meta.id);
    }
    let _ = fs::remove_dir(&dir);
    Ok(gone.len())
}

/// Everything in the tray, in the order it was added, and leaves the tray empty.
pub fn tray_take(paths: &Paths, session: &str) -> Res<Vec<Media>> {
    let (_lock, dir) = tray(paths, session)?;
    let media = entries(&dir)
        .into_iter()
        .map(|meta| {
            let bytes = load(&dir, &meta)?;
            Ok(Media {
                name: meta.name,
                kind: meta.kind,
                mime: meta.mime,
                bytes,
                width: meta.width,
                height: meta.height,
                source_sha256: meta.source_sha256,
                note: meta.note,
            })
        })
        .collect::<Res<Vec<_>>>()?;
    clear(&dir);
    Ok(media)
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
    let mut bytes = vec![];
    file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(io(&shown))?;
    if bytes.len() > MAX_FILE {
        return err("LIMIT", format!("{shown}: lớn hơn 12 MiB. Thu nhỏ hoặc cắt bớt rồi thử lại"));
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
}

/// `ntl attach`: `{session, items}`, plus `added` (ids) after add and paste, `removed` (count) after remove.
/// `dir` is where relative file names start.
pub fn run(paths: &Paths, dir: &Path, session: &str, command: Cmd) -> Res<Value> {
    valid_session(session)?;
    let add = |inputs| -> Res<Value> {
        let added = tray_add(paths, session, inputs)?;
        Ok(json!({"added": added.iter().map(|a| &a["id"]).collect::<Vec<_>>()}))
    };
    let mut result = match command {
        Cmd::Add { files } => {
            // Before reading anything: eight files of 12 MiB is all we are willing to hold.
            if files.len() > MAX_FILES {
                return err("LIMIT", format!("tối đa {MAX_FILES} tệp một lần. Gửi thành nhiều đợt"));
            }
            add(files.iter().map(|f| from_file(&dir.join(f))).collect::<Res<_>>()?)?
        }
        Cmd::Paste => add(vec![from_clipboard()?])?,
        Cmd::List => json!({}),
        Cmd::Remove { id } => json!({"removed": tray_remove(paths, session, &id)?}),
    };
    result["session"] = json!(session);
    result["items"] = json!(tray_list(paths, session)?);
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
    fn a_taken_tray_is_in_order_and_empty_and_a_view_needs_a_real_id() {
        let (dir, paths) = scratch("take");
        let text = |name: &str, body: &str| Input { name: name.into(), bytes: body.into() };
        tray_add(&paths, "s1", vec![text("b.txt", "hai"), text("a.txt", "một")]).unwrap();
        let added = tray_add(&paths, "s1", vec![text("c.txt", "ba")]).unwrap();
        let held = paths.state.join("attach/s1");
        let (value, image) = view(&held, added[0]["id"].as_str().unwrap()).unwrap();
        assert_eq!((value["text"].as_str(), image), (Some("ba"), None));
        for bad in ["att_../../../etc", "att_0123456789AB", "../x"] {
            assert_eq!(view(&held, bad).unwrap_err().code, "SCHEMA");
        }
        let taken = tray_take(&paths, "s1").unwrap();
        assert_eq!(taken.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["b.txt", "a.txt", "c.txt"]);
        assert!(tray_take(&paths, "s1").unwrap().is_empty());
        assert!(!held.exists());
        assert_eq!(tray_take(&paths, "../s1").err().unwrap().code, "SCHEMA");
        fs::remove_dir_all(dir).unwrap();
    }
}
