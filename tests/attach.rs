//! `ntl attach` as a user meets it: what reaches the tray, what is changed on the way, and what is refused.
mod common;

use common::Env;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::Value;
use std::fs;
use std::io::Cursor;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Instant;

fn file(env: &Env, name: &str, bytes: &[u8]) -> String {
    let path = env.dir.join(name);
    fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().to_string()
}

fn attach(env: &Env, session: &str, args: &[&str]) -> common::Out {
    env.ntl(&[&["attach", "--session", session], args].concat())
}

fn add(env: &Env, paths: &[&str]) -> Vec<Value> {
    let out = attach(env, "s", &[&["add"], paths].concat());
    assert_eq!(out.code, 0, "{}", out.json);
    out.json["items"].as_array().unwrap().clone()
}

/// The refusal's code and message; nothing may be left in the tray.
fn refused(env: &Env, path: &str) -> (String, String) {
    let out = attach(env, "s", &["add", path]);
    assert_ne!(out.code, 0, "{}", out.json);
    assert_eq!(attach(env, "s", &["list"]).json["items"], serde_json::json!([]));
    (out.json["error"].as_str().unwrap().into(), out.json["message"].as_str().unwrap().into())
}

fn stored(env: &Env, item: &Value) -> PathBuf {
    env.dir.join("state/ntl/attach/s").join(format!("{}.bin", item["id"].as_str().unwrap()))
}

fn encoded(image: RgbImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(vec![]);
    DynamicImage::ImageRgb8(image).write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// Left half red, right half blue.
fn two_tone(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, _| if x < width / 2 { Rgb([255, 0, 0]) } else { Rgb([0, 0, 255]) })
}

/// A JPEG carrying EXIF "rotate 90° clockwise" and a comment that must not survive.
fn camera_jpeg() -> Vec<u8> {
    let jpeg = encoded(two_tone(64, 32), ImageFormat::Jpeg);
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
    exif.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    let mut out = jpeg[..2].to_vec();
    for (marker, body) in [(0xe1u8, exif.as_slice()), (0xfe, b"GPS-10.7769N-106.7009E")] {
        out.extend([0xff, marker]);
        out.extend((body.len() as u16 + 2).to_be_bytes());
        out.extend(body);
    }
    out.extend(&jpeg[2..]);
    out
}

/// A valid PDF with `pages` pages, each saying which one it is.
fn pdf(pages: usize) -> Vec<u8> {
    let kids: String = (0..pages).map(|i| format!("{} 0 R ", 4 + 2 * i)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [ {kids}] /Count {pages} >>"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for i in 0..pages {
        let content = format!("BT /F1 24 Tf 20 100 Td (Xin chao trang {}) Tj ET", i + 1);
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 144] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let mut out = "%PDF-1.4\n".to_string();
    let mut offsets = vec![];
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    out.into_bytes()
}

#[test]
fn a_photo_is_turned_upright_and_loses_its_metadata() {
    let env = Env::new();
    let original = camera_jpeg();
    assert!(original.windows(3).any(|w| w == b"GPS"));
    let items = add(&env, &[&file(&env, "photo.jpg", &original)]);
    assert_eq!((items[0]["width"].as_u64(), items[0]["height"].as_u64()), (Some(32), Some(64)));
    let path = stored(&env, &items[0]);
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    let out = fs::read(path).unwrap();
    for secret in [&b"Exif"[..], b"GPS-"] {
        assert!(!out.windows(secret.len()).any(|w| w == secret));
    }
    let upright = image::load_from_memory(&out).unwrap().into_rgb8();
    // Turned clockwise, the left (red) half is now on top.
    assert!(upright.get_pixel(16, 8)[0] > 200 && upright.get_pixel(16, 56)[2] > 200);
}

#[test]
fn content_decides_not_the_name_order_is_kept_and_big_images_shrink() {
    let env = Env::new();
    let png = file(&env, "notes.txt", &encoded(two_tone(3000, 1000), ImageFormat::Png));
    let text = file(&env, "shot.png", "ghi chú của tôi\n".as_bytes());
    let webp = file(&env, "w", &encoded(two_tone(20, 10), ImageFormat::WebP));
    let items = add(&env, &[&png, &text, &webp]);
    let seen: Vec<_> = items.iter().map(|i| (i["name"].as_str().unwrap(), i["kind"].as_str().unwrap())).collect();
    assert_eq!(seen, [("notes.txt", "image"), ("shot.png", "text"), ("w", "image")]);
    assert_eq!((items[0]["width"].as_u64(), items[0]["height"].as_u64()), (Some(1568), Some(523)));
    assert_eq!(items[0]["mime"], "image/png");
    assert_eq!(fs::read(stored(&env, &items[1])).unwrap(), "ghi chú của tôi\n".as_bytes());
}

#[test]
fn a_decompression_bomb_is_refused_from_its_header() {
    fn crc(data: &[u8]) -> u32 {
        !data
            .iter()
            .fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| (c >> 1) ^ (0xedb8_8320 & (!(c & 1)).wrapping_add(1))))
    }
    let env = Env::new();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = b"IHDR".to_vec();
    header.extend(60000u32.to_be_bytes());
    header.extend(60000u32.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    for chunk in [header, b"IDAT\x78\x9c\x03\x00\x00\x00\x00\x01".to_vec(), b"IEND".to_vec()] {
        png.extend((chunk.len() as u32 - 4).to_be_bytes());
        png.extend(&chunk);
        png.extend(crc(&chunk).to_be_bytes());
    }
    let started = Instant::now();
    let (code, message) = refused(&env, &file(&env, "bomb.png", &png));
    assert_eq!(code, "LIMIT");
    assert!(message.contains("megapixel"), "{message}");
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn damaged_unknown_and_oversized_files_are_refused() {
    let env = Env::new();
    let noisy = RgbImage::from_fn(200, 200, |x, y| Rgb([(x * 37 + y * 91) as u8, (x * y) as u8, (x + y * 3) as u8]));
    for (name, format) in [("a.png", ImageFormat::Png), ("a.jpg", ImageFormat::Jpeg), ("a.webp", ImageFormat::WebP)] {
        let whole = encoded(noisy.clone(), format);
        let (code, _) = refused(&env, &file(&env, name, &whole[..whole.len() / 2]));
        assert_eq!(code, "BAD_FILE", "{name}");
    }
    assert_eq!(refused(&env, &file(&env, "a.gif", b"GIF89a\x01\0\x01\0\0\0\0;")).0, "UNSUPPORTED");
    assert_eq!(refused(&env, &file(&env, "big.txt", &vec![b'a'; 256 * 1024 + 1])).0, "LIMIT");
    assert_eq!(refused(&env, &file(&env, "huge.png", &vec![0; 12 * 1024 * 1024 + 1])).0, "LIMIT");
    let nine: Vec<String> = (0..9).map(|i| file(&env, &format!("{i}.txt"), b"x")).collect();
    let out = attach(&env, "s", &[&["add"], &nine.iter().map(String::as_str).collect::<Vec<_>>()[..]].concat());
    assert_eq!(out.json["error"], "LIMIT");
}

#[test]
fn a_pdf_gives_page_images_and_its_text() {
    let env = Env::new();
    let items = add(&env, &[&file(&env, "doc.pdf", &pdf(2))]);
    let seen: Vec<_> = items.iter().map(|i| (i["name"].as_str().unwrap(), i["kind"].as_str().unwrap())).collect();
    assert_eq!(seen, [("doc.pdf (trang 1)", "pdf_page"), ("doc.pdf (trang 2)", "pdf_page"), ("doc.pdf", "pdf_text")]);
    // 300×144 points at 110 dpi.
    assert_eq!((items[0]["width"].as_u64(), items[0]["height"].as_u64()), (Some(459), Some(220)));
    let page = image::load_from_memory(&fs::read(stored(&env, &items[0])).unwrap()).unwrap().into_luma8();
    assert!(page.pixels().any(|p| p[0] < 100), "the page is blank");
    let text = fs::read_to_string(stored(&env, &items[2])).unwrap();
    assert!(text.contains("Xin chao trang 1") && text.contains("Xin chao trang 2"), "{text}");
}

#[test]
fn pdfs_that_are_too_long_or_broken_are_refused() {
    let env = Env::new();
    let (code, message) = refused(&env, &file(&env, "long.pdf", &pdf(11)));
    assert_eq!(code, "LIMIT");
    assert!(message.contains("11 trang"), "{message}");
    assert_eq!(refused(&env, &file(&env, "bad.pdf", b"%PDF-1.4\nnot really")).0, "BAD_FILE");
}

#[test]
fn secrets_sensitive_names_and_symlinks_stay_on_the_machine() {
    let env = Env::new();
    let key = format!("key = sk-{}\n", "a1B2".repeat(8));
    assert_eq!(refused(&env, &file(&env, "config.txt", key.as_bytes())).0, "SECRET");
    assert_eq!(refused(&env, &file(&env, ".env", b"A=1\n")).0, "POLICY");
    let real = file(&env, "real.txt", b"hello");
    let link = env.dir.join("link.txt");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(refused(&env, link.to_str().unwrap()).0, "PATH");
    assert_eq!(refused(&env, env.dir.to_str().unwrap()).0, "PATH");
    // A directory link does not launder a sensitive place.
    fs::create_dir(env.dir.join(".ssh")).unwrap();
    file(&env, ".ssh/known_hosts", b"host");
    std::os::unix::fs::symlink(env.dir.join(".ssh"), env.dir.join("innocent")).unwrap();
    assert_eq!(refused(&env, env.dir.join("innocent/known_hosts").to_str().unwrap()).0, "POLICY");
}

#[test]
fn each_session_has_its_own_tray_entries_can_be_removed_and_expire() {
    let env = Env::new();
    let items = add(&env, &[&file(&env, "a.txt", b"a"), &file(&env, "b.txt", b"b")]);
    assert_eq!(attach(&env, "other", &["list"]).json["items"], serde_json::json!([]));
    let id = items[0]["id"].as_str().unwrap();
    assert_eq!(attach(&env, "other", &["remove", id]).json["error"], "NOT_FOUND");
    let out = attach(&env, "s", &["remove", id]);
    assert_eq!((out.json["removed"].as_u64(), out.json["items"][0]["name"].as_str()), (Some(1), Some("b.txt")));
    assert!(!stored(&env, &items[0]).exists());
    assert_eq!(attach(&env, "../x", &["list"]).json["error"], "SCHEMA");

    fs::write(env.dir.join("clock"), "3000").unwrap();
    assert_eq!(attach(&env, "s", &["list"]).json["items"].as_array().unwrap().len(), 1);
    fs::write(env.dir.join("clock"), "3601").unwrap();
    // Any session's visit clears what expired elsewhere.
    attach(&env, "other", &["list"]);
    assert!(!stored(&env, &items[1]).exists());
    assert_eq!(attach(&env, "s", &["list"]).json["items"], serde_json::json!([]));

    add(&env, &[&file(&env, "c.txt", b"c")]);
    assert_eq!(attach(&env, "s", &["remove", "all"]).json["items"], serde_json::json!([]));
}

#[test]
fn paste_takes_the_clipboard_image_and_refuses_anything_else() {
    let env = Env::new();
    let bin = env.dir.join("bin");
    fs::create_dir(&bin).unwrap();
    let paste = |targets: &str| {
        let script = format!(
            "#!/bin/sh\ncase \"$4\" in TARGETS) printf '{targets}\\n';; image/png) cat '{}';; *) exit 1;; esac\n",
            env.dir.join("clip.png").display()
        );
        fs::write(bin.join("xclip"), script).unwrap();
        fs::set_permissions(bin.join("xclip"), fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", bin.display());
        common::parse(env.command(&["attach", "--session", "s", "paste"]).env("PATH", path).output().unwrap())
    };
    let out = paste("UTF8_STRING");
    assert_eq!(out.json["error"], "SCHEMA", "{}", out.json);
    file(&env, "clip.png", &encoded(two_tone(40, 20), ImageFormat::Png));
    let out = paste("TARGETS\\nimage/png");
    assert_eq!(out.code, 0, "{}", out.json);
    let item = &out.json["items"][0];
    assert_eq!((item["name"].as_str(), item["width"].as_u64()), (Some("clipboard.png"), Some(40)));
}
