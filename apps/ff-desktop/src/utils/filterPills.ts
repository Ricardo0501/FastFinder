import type { FilterPill } from "../types";

export const FILTER_PILLS: FilterPill[] = [
  { id: "folders", label: "Carpetas", token: "folder:", hint: "Solo carpetas" },
  { id: "code", label: "Código", token: "type:code", hint: "Código fuente y config" },
  { id: "images", label: "Imágenes", token: "type:image", hint: "PNG, JPG, SVG, WebP..." },
  { id: "docs", label: "Documentos", token: "type:doc", hint: "PDF, Word, Excel, MD..." },
  { id: "video", label: "Video", token: "type:video", hint: "MP4, MKV, MOV..." },
  { id: "audio", label: "Audio", token: "type:audio", hint: "MP3, FLAC, WAV..." },
  { id: "large", label: "> 50 MB", token: "size:>50mb", hint: "Archivos grandes" },
  { id: "today", label: "Hoy", token: "dm:today", hint: "Modificados hoy" },
];

export function isPillActive(query: string, token: string): boolean {
  const parts = query.trim().toLowerCase().split(/\s+/);
  return parts.includes(token.toLowerCase());
}

export function togglePillInQuery(query: string, token: string): string {
  const parts = query.trim().split(/\s+/).filter(Boolean);
  const lowerToken = token.toLowerCase();
  const existingIdx = parts.findIndex((p) => p.toLowerCase() === lowerToken);

  if (existingIdx >= 0) {
    parts.splice(existingIdx, 1);
  } else {
    // Mutually exclusive type/folder pills replace each other cleanly for intuitive UX.
    const isKindToken = lowerToken === "folder:" || lowerToken.startsWith("type:");
    if (isKindToken) {
      const cleaned = parts.filter(
        (p) => p.toLowerCase() !== "folder:" && !p.toLowerCase().startsWith("type:")
      );
      cleaned.push(token);
      return cleaned.join(" ") + " ";
    }
    parts.push(token);
  }

  return parts.length > 0 ? parts.join(" ") + " " : "";
}
