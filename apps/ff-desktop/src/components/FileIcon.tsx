import {
  File,
  FileArchive,
  FileAudio,
  FileCode2,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Folder,
  Terminal,
} from "lucide-react";
import { getExtension } from "../utils/format";

interface FileIconProps {
  name: string;
  isDir: boolean;
  className?: string;
}

const CODE_EXTS = new Set([
  "rs", "ts", "tsx", "js", "jsx", "py", "go", "c", "cpp", "h", "hpp",
  "java", "cs", "json", "toml", "yaml", "yml", "html", "css", "scss", "sql",
]);
const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "webp", "gif", "svg", "ico", "bmp", "avif"]);
const VIDEO_EXTS = new Set(["mp4", "mkv", "mov", "avi", "webm", "wmv"]);
const AUDIO_EXTS = new Set(["mp3", "flac", "wav", "aac", "ogg", "opus", "m4a"]);
const ARCHIVE_EXTS = new Set(["zip", "7z", "rar", "tar", "gz", "xz", "zst", "iso"]);
const SHEET_EXTS = new Set(["xls", "xlsx", "csv", "ods"]);
const EXE_EXTS = new Set(["exe", "msi", "bat", "cmd", "ps1", "sh", "appimage", "deb"]);
const DOC_EXTS = new Set(["pdf", "doc", "docx", "txt", "md", "rtf", "epub"]);

export function FileIcon({ name, isDir, className = "w-4 h-4" }: FileIconProps) {
  if (isDir) {
    return <Folder className={`${className} text-amber-400 fill-amber-400/20 shrink-0`} />;
  }
  const ext = getExtension(name, false);
  if (CODE_EXTS.has(ext)) {
    return <FileCode2 className={`${className} text-cyan-400 shrink-0`} />;
  }
  if (IMAGE_EXTS.has(ext)) {
    return <FileImage className={`${className} text-pink-400 shrink-0`} />;
  }
  if (VIDEO_EXTS.has(ext)) {
    return <FileVideo className={`${className} text-purple-400 shrink-0`} />;
  }
  if (AUDIO_EXTS.has(ext)) {
    return <FileAudio className={`${className} text-emerald-400 shrink-0`} />;
  }
  if (ARCHIVE_EXTS.has(ext)) {
    return <FileArchive className={`${className} text-orange-400 shrink-0`} />;
  }
  if (SHEET_EXTS.has(ext)) {
    return <FileSpreadsheet className={`${className} text-green-400 shrink-0`} />;
  }
  if (EXE_EXTS.has(ext)) {
    return <Terminal className={`${className} text-sky-400 shrink-0`} />;
  }
  if (DOC_EXTS.has(ext)) {
    return <FileText className={`${className} text-blue-400 shrink-0`} />;
  }
  return <File className={`${className} text-zinc-400 shrink-0`} />;
}
