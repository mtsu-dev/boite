//! What the end of a file's name says about it.

pub fn mime(extension: &str) -> &'static str {
    match extension {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "m4v" => "video/x-m4v",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

pub(super) fn language(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "ts" => "typescript",
        "tsx" => "tsx",
        "js" => "javascript",
        "jsx" => "jsx",
        "json" => "json",
        "md" => "markdown",
        "svelte" => "svelte",
        "rs" => "rust",
        "py" => "python",
        "go" => "go",
        "css" => "css",
        "html" => "html",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "sh" => "shell",
        "ps1" => "powershell",
        "sql" => "sql",
        "c" | "h" => "c",
        "cpp" => "cpp",
        "java" => "java",
        "kt" => "kotlin",
        "rb" => "ruby",
        "php" => "php",
        "xml" => "xml",
        "txt" => "plaintext",
        _ => return None,
    })
}
