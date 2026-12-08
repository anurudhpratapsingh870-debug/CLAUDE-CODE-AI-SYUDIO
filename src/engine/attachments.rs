use crate::engine::llm_router::ImageAttachment;
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use std::path::{Path, PathBuf};

/// Maximum size for a single attached image (8 MiB).
pub const MAX_IMAGE_ATTACHMENT_BYTES: usize = 8 * 1024 * 1024;
/// Maximum raw text bytes captured from a single attached file for AI prompt context (64 KiB).
pub const MAX_FILE_CONTEXT_BYTES: usize = 64 * 1024;

/// A dropped, pasted, or picked non-image file attached directly to the composer message context.
#[derive(Debug, Clone)]
pub struct ComposerFileAttachment {
    pub label: String,
    pub display_path: String,
    pub content: String,
    pub line_count: usize,
    pub byte_len: usize,
    pub truncated: bool,
}

/// Result of reading the host OS clipboard for screenshot bitmaps or copied files.
#[derive(Debug, Default)]
pub struct ClipboardPayload {
    pub images: Vec<ImageAttachment>,
    pub file_paths: Vec<PathBuf>,
}

/// Detect an image MIME type from raw magic bytes, file extension, or explicit MIME hint.
/// Returns `None` if the payload is not a supported image format.
pub fn detect_image_mime(
    name_or_path: Option<&str>,
    mime_hint: Option<&str>,
    bytes: &[u8],
) -> Option<&'static str> {
    // 1. Magic-byte inspection (most reliable for raw screenshots / browser drops)
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 2 && &bytes[..2] == b"BM" {
        return Some("image/bmp");
    }

    // 2. Explicit MIME hint
    if let Some(m) = mime_hint {
        let ml = m.trim().to_lowercase();
        if ml.starts_with("image/png") {
            return Some("image/png");
        }
        if ml.starts_with("image/jpeg") || ml.starts_with("image/jpg") {
            return Some("image/jpeg");
        }
        if ml.starts_with("image/webp") {
            return Some("image/webp");
        }
        if ml.starts_with("image/gif") {
            return Some("image/gif");
        }
        if ml.starts_with("image/bmp") {
            return Some("image/bmp");
        }
    }

    // 3. Filename / path extension fallback
    if let Some(name) = name_or_path {
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        return match ext.as_str() {
            "png" => Some("image/png"),
            "jpg" | "jpeg" => Some("image/jpeg"),
            "webp" => Some("image/webp"),
            "gif" => Some("image/gif"),
            "bmp" => Some("image/bmp"),
            _ => None,
        };
    }

    None
}

/// Build an `ImageAttachment` from raw bytes with validation and automatic MIME detection.
pub fn build_image_attachment(
    label: String,
    mime_hint: Option<&str>,
    bytes: &[u8],
) -> Result<ImageAttachment, String> {
    if bytes.is_empty() {
        return Err("Image payload is empty.".to_string());
    }
    if bytes.len() > MAX_IMAGE_ATTACHMENT_BYTES {
        return Err(format!(
            "Image '{}' exceeds 8 MB limit ({:.1} MB).",
            label,
            bytes.len() as f64 / (1024.0 * 1024.0)
        ));
    }
    let mime = detect_image_mime(Some(&label), mime_hint, bytes).unwrap_or("image/png");
    Ok(ImageAttachment {
        label,
        mime_type: mime.to_string(),
        base64_data: BASE64_STANDARD.encode(bytes),
    })
}

/// Parse a pasted `data:image/<type>;base64,<payload>` URI directly into an `ImageAttachment`.
pub fn parse_data_uri_image(raw: &str) -> Option<Result<ImageAttachment, String>> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix("data:image/")?;
    let (meta, b64) = rest.split_once(',')?;
    if !meta.to_lowercase().contains(";base64") {
        return None;
    }
    let subtype = meta.split(';').next().unwrap_or("png").trim().to_lowercase();
    let mime = match subtype.as_str() {
        "jpeg" | "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/png",
    };
    let clean_b64: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    match BASE64_STANDARD.decode(clean_b64.as_bytes()) {
        Ok(bytes) => {
            let ext = match mime {
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/gif" => "gif",
                _ => "png",
            };
            Some(build_image_attachment(
                format!("pasted_image.{}", ext),
                Some(mime),
                &bytes,
            ))
        }
        Err(e) => Some(Err(format!("Invalid pasted image data URI: {}", e))),
    }
}

/// Build a text/code `ComposerFileAttachment` from raw bytes, rejecting binary non-UTF8 payloads cleanly.
pub fn build_file_attachment_from_bytes(
    label: String,
    display_path: String,
    bytes: &[u8],
) -> Result<ComposerFileAttachment, String> {
    let sample_len = bytes.len().min(4096);
    if bytes[..sample_len].contains(&0u8) {
        return Err(format!(
            "'{}' appears to be a binary file and cannot be embedded as text context.",
            label
        ));
    }

    let truncated = bytes.len() > MAX_FILE_CONTEXT_BYTES;
    let slice = if truncated {
        &bytes[..MAX_FILE_CONTEXT_BYTES]
    } else {
        bytes
    };
    let content = String::from_utf8_lossy(slice).to_string();
    let line_count = content.lines().count().max(1);

    Ok(ComposerFileAttachment {
        label,
        display_path,
        content,
        line_count,
        byte_len: bytes.len(),
        truncated,
    })
}

/// Read a local file path into a `ComposerFileAttachment` with workspace-relative display formatting.
pub fn build_file_attachment_from_path(
    path: &Path,
    workspace_root: Option<&Path>,
) -> Result<ComposerFileAttachment, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Could not access '{}': {}", path.display(), e))?;
    if meta.is_dir() {
        return Err(format!(
            "'{}' is a directory; drop individual files or use Open Folder.",
            path.display()
        ));
    }

    let bytes = std::fs::read(path)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let label = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "attachment.txt".to_string());
    let display_path = if let Some(root) = workspace_root {
        path.strip_prefix(root)
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.to_string_lossy().to_string())
    } else {
        path.to_string_lossy().to_string()
    };

    build_file_attachment_from_bytes(label, display_path, &bytes)
}

/// Format attached files and images into a structured prompt context block for the AI model.
pub fn format_attachments_for_ai_context(
    files: &[ComposerFileAttachment],
    images: &[ImageAttachment],
) -> String {
    let mut sections: Vec<String> = Vec::new();

    if !images.is_empty() {
        let names: Vec<String> = images
            .iter()
            .enumerate()
            .map(|(i, img)| format!("{}. {} ({})", i + 1, img.label, img.mime_type))
            .collect();
        sections.push(format!(
            "ATTACHED IMAGES / SCREENSHOTS ({}):\n{}",
            images.len(),
            names.join("\n")
        ));
    }

    if !files.is_empty() {
        let mut blocks = Vec::new();
        for f in files {
            let trunc_note = if f.truncated {
                " [truncated to 64 KB]"
            } else {
                ""
            };
            blocks.push(format!(
                "--- FILE: {} ({} lines, {} bytes){} ---\n{}\n--- END FILE ---",
                f.display_path, f.line_count, f.byte_len, trunc_note, f.content
            ));
        }
        sections.push(format!(
            "ATTACHED FILE CONTENTS ({}):\n{}",
            files.len(),
            blocks.join("\n\n")
        ));
    }

    sections.join("\n\n")
}

/// Format a human-readable attachment summary badge line for display in the chat thread bubble.
pub fn format_attachment_summary_line(
    files: &[ComposerFileAttachment],
    images: &[ImageAttachment],
) -> String {
    let mut tags: Vec<String> = Vec::new();
    for img in images {
        tags.push(format!("[Image: {}]", img.label));
    }
    for f in files {
        tags.push(format!("[File: {}]", f.display_path));
    }
    tags.join(" ")
}

/// Read screenshot image data or copied file paths directly from the OS clipboard
/// (zero extra native dependencies: uses STA PowerShell on Windows, osascript on macOS,
/// and wl-paste/xclip on Linux).
pub fn read_os_clipboard_attachments() -> Result<ClipboardPayload, String> {
    #[cfg(target_os = "windows")]
    {
        read_windows_clipboard_attachments()
    }
    #[cfg(target_os = "macos")]
    {
        read_macos_clipboard_attachments()
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        read_linux_clipboard_attachments()
    }
}

#[cfg(target_os = "windows")]
fn read_windows_clipboard_attachments() -> Result<ClipboardPayload, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let tmp_png = std::env::temp_dir().join(format!(
        "castforge_clip_{}.png",
        uuid::Uuid::new_v4().simple()
    ));
    let tmp_str = tmp_png.to_string_lossy().replace('\'', "''");

    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         Add-Type -AssemblyName System.Drawing; \
         if ([System.Windows.Forms.Clipboard]::ContainsImage()) {{ \
             $img = [System.Windows.Forms.Clipboard]::GetImage(); \
             if ($null -ne $img) {{ \
                 $img.Save('{tmp}', [System.Drawing.Imaging.ImageFormat]::Png); \
                 $img.Dispose(); \
                 Write-Output 'CF_CLIP_IMAGE'; \
                 exit 0; \
             }} \
         }}; \
         if ([System.Windows.Forms.Clipboard]::ContainsFileDropList()) {{ \
             $files = [System.Windows.Forms.Clipboard]::GetFileDropList(); \
             foreach ($f in $files) {{ Write-Output ('CF_CLIP_FILE:' + $f) }}; \
             exit 0; \
         }}; \
         Write-Output 'CF_CLIP_NONE';",
        tmp = tmp_str
    );

    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Clipboard helper failed: {}", e))?;

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut payload = ClipboardPayload::default();

    for line in stdout.lines() {
        let t = line.trim();
        if t == "CF_CLIP_IMAGE" {
            if let Ok(bytes) = std::fs::read(&tmp_png) {
                let _ = std::fs::remove_file(&tmp_png);
                let label = format!(
                    "screenshot_{}.png",
                    chrono::Utc::now().format("%H%M%S")
                );
                payload
                    .images
                    .push(build_image_attachment(label, Some("image/png"), &bytes)?);
            }
        } else if let Some(path_str) = t.strip_prefix("CF_CLIP_FILE:") {
            let p = PathBuf::from(path_str.trim());
            if p.exists() {
                payload.file_paths.push(p);
            }
        }
    }
    let _ = std::fs::remove_file(&tmp_png);
    Ok(payload)
}

#[cfg(target_os = "macos")]
fn read_macos_clipboard_attachments() -> Result<ClipboardPayload, String> {
    let tmp_png = std::env::temp_dir().join(format!(
        "castforge_clip_{}.png",
        uuid::Uuid::new_v4().simple()
    ));
    let tmp_str = tmp_png.to_string_lossy().replace('"', "\\\"");
    let script = format!(
        "try\n\
         set imgData to the clipboard as «class PNGf»\n\
         set outFile to open for access POSIX file \"{tmp}\" with write permission\n\
         write imgData to outFile\n\
         close access outFile\n\
         return \"OK\"\n\
         on error\n\
         return \"NONE\"\n\
         end try",
        tmp = tmp_str
    );

    let out = std::process::Command::new("osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("macOS clipboard check failed: {}", e))?;

    let mut payload = ClipboardPayload::default();
    if String::from_utf8_lossy(&out.stdout).trim() == "OK" {
        if let Ok(bytes) = std::fs::read(&tmp_png) {
            let _ = std::fs::remove_file(&tmp_png);
            let label = format!("screenshot_{}.png", chrono::Utc::now().format("%H%M%S"));
            payload
                .images
                .push(build_image_attachment(label, Some("image/png"), &bytes)?);
        }
    }
    let _ = std::fs::remove_file(&tmp_png);
    Ok(payload)
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn read_linux_clipboard_attachments() -> Result<ClipboardPayload, String> {
    let mut payload = ClipboardPayload::default();
    let candidate = std::process::Command::new("wl-paste")
        .args(["-t", "image/png"])
        .output()
        .ok()
        .filter(|o| o.status.success() && !o.stdout.is_empty())
        .or_else(|| {
            std::process::Command::new("xclip")
                .args(["-selection", "clipboard", "-t", "image/png", "-o"])
                .output()
                .ok()
                .filter(|o| o.status.success() && !o.stdout.is_empty())
        });

    if let Some(out) = candidate {
        let label = format!("screenshot_{}.png", chrono::Utc::now().format("%H%M%S"));
        payload.images.push(build_image_attachment(
            label,
            Some("image/png"),
            &out.stdout,
        )?);
    }
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_image_mime_from_magic_bytes_even_without_extension() {
        let png_header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        assert_eq!(detect_image_mime(None, None, png_header), Some("image/png"));

        let jpg_header = b"\xFF\xD8\xFF\xE0\x00\x10JFIF";
        assert_eq!(detect_image_mime(None, None, jpg_header), Some("image/jpeg"));

        let webp_header = b"RIFF\x24\x00\x00\x00WEBP";
        assert_eq!(
            detect_image_mime(None, None, webp_header),
            Some("image/webp")
        );

        assert_eq!(detect_image_mime(Some("main.rs"), None, b"fn main() {}"), None);
    }

    #[test]
    fn parses_pasted_data_uri_image() {
        let png_bytes = b"\x89PNG\r\n\x1a\nhello";
        let uri = format!(
            "data:image/png;base64,{}",
            BASE64_STANDARD.encode(png_bytes)
        );
        let parsed = parse_data_uri_image(&uri)
            .expect("should match data URI")
            .expect("should decode cleanly");
        assert_eq!(parsed.mime_type, "image/png");
        assert_eq!(parsed.base64_data, BASE64_STANDARD.encode(png_bytes));
    }

    #[test]
    fn formats_file_and_image_attachments_into_ai_context() {
        let f = build_file_attachment_from_bytes(
            "config.toml".to_string(),
            "config.toml".to_string(),
            b"port = 3000\nmode = \"dev\"\n",
        )
        .expect("utf8 file");
        let img = build_image_attachment(
            "ui_bug.png".to_string(),
            Some("image/png"),
            b"\x89PNG\r\n\x1a\n1234",
        )
        .expect("png");

        let ctx = format_attachments_for_ai_context(&[f], &[img]);
        assert!(ctx.contains("ATTACHED IMAGES / SCREENSHOTS (1)"));
        assert!(ctx.contains("ui_bug.png"));
        assert!(ctx.contains("ATTACHED FILE CONTENTS (1)"));
        assert!(ctx.contains("port = 3000"));
    }

    #[test]
    fn rejects_binary_non_image_file_gracefully() {
        let res = build_file_attachment_from_bytes(
            "archive.bin".to_string(),
            "archive.bin".to_string(),
            &[0x7f, b'E', b'L', b'F', 0x00, 0x01],
        );
        assert!(res.is_err());
    }
}
