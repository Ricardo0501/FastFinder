//! Semantic file categories mapped from interned extensions.

/// High-level file categories used for instant `type:` filtering and UI pills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FileCategory {
    All = 0,
    Folder = 1,
    Code = 2,
    Image = 3,
    Video = 4,
    Audio = 5,
    Document = 6,
    Archive = 7,
    Executable = 8,
    Other = 9,
}

impl FileCategory {
    /// Classifies a lowercased (or mixed-case) file extension without leading dot.
    pub fn from_ext(ext: &str) -> Self {
        let lower = ext.to_ascii_lowercase();
        match lower.as_str() {
            "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "c" | "cc"
            | "cpp" | "cxx" | "h" | "hpp" | "java" | "kt" | "kts" | "swift" | "cs" | "rb"
            | "php" | "lua" | "zig" | "sh" | "bash" | "zsh" | "ps1" | "sql" | "html" | "css"
            | "scss" | "sass" | "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "vue"
            | "svelte" => Self::Code,

            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "tif" | "tiff"
            | "avif" | "heic" | "heif" | "raw" | "psd" | "ai" => Self::Image,

            "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" => {
                Self::Video
            }

            "mp3" | "flac" | "wav" | "aac" | "ogg" | "opus" | "m4a" | "wma" | "aiff" => Self::Audio,

            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf"
            | "odt" | "ods" | "odp" | "csv" | "epub" => Self::Document,

            "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "iso" | "cab" => {
                Self::Archive
            }

            "exe" | "msi" | "msix" | "bat" | "cmd" | "appimage" | "deb" | "rpm" | "dmg" | "pkg"
            | "dll" | "so" | "dylib" => Self::Executable,

            _ => Self::Other,
        }
    }

    /// Parses English and Spanish category aliases for `type:` queries.
    pub fn from_str_alias(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "todo" | "todos" => Some(Self::All),
            "folder" | "folders" | "dir" | "dirs" | "carpeta" | "carpetas" => Some(Self::Folder),
            "code" | "src" | "dev" | "codigo" | "código" => Some(Self::Code),
            "img" | "image" | "images" | "pic" | "pics" | "imagen" | "imagenes" | "imágenes"
            | "foto" | "fotos" => Some(Self::Image),
            "vid" | "video" | "videos" | "vídeo" | "vídeos" => Some(Self::Video),
            "aud" | "audio" | "music" | "musica" | "música" => Some(Self::Audio),
            "doc" | "docs" | "document" | "documents" | "documento" | "documentos" => {
                Some(Self::Document)
            }
            "zip" | "archive" | "archives" | "compressed" | "comprimido" | "comprimidos"
            | "archivo" => Some(Self::Archive),
            "exe" | "app" | "apps" | "bin" | "executable" | "ejecutable" | "ejecutables" => {
                Some(Self::Executable)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_from_ext_and_aliases() {
        assert_eq!(FileCategory::from_ext("rs"), FileCategory::Code);
        assert_eq!(FileCategory::from_ext("PNG"), FileCategory::Image);
        assert_eq!(FileCategory::from_ext("mkv"), FileCategory::Video);
        assert_eq!(FileCategory::from_ext("flac"), FileCategory::Audio);
        assert_eq!(FileCategory::from_ext("Pdf"), FileCategory::Document);
        assert_eq!(FileCategory::from_ext("zst"), FileCategory::Archive);
        assert_eq!(FileCategory::from_ext("exe"), FileCategory::Executable);
        assert_eq!(FileCategory::from_ext("unknownxyz"), FileCategory::Other);

        assert_eq!(
            FileCategory::from_str_alias("imagenes"),
            Some(FileCategory::Image)
        );
        assert_eq!(
            FileCategory::from_str_alias("código"),
            Some(FileCategory::Code)
        );
        assert_eq!(
            FileCategory::from_str_alias("carpetas"),
            Some(FileCategory::Folder)
        );
        assert_eq!(FileCategory::from_str_alias("nonexistent"), None);
    }
}
