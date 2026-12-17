export function formatBytes(bytes: number, isDir = false): string {
  if (isDir) return "Carpeta";
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return idx === 0 ? `${val} B` : `${val.toFixed(val >= 10 ? 1 : 2)} ${units[idx]}`;
}

export function formatDate(mtimeSecs: number): string {
  if (!mtimeSecs || mtimeSecs <= 0) return "—";
  const d = new Date(mtimeSecs * 1000);
  const now = Date.now();
  const diffMin = Math.floor((now - d.getTime()) / 60000);
  if (diffMin >= 0 && diffMin < 1) return "Ahora";
  if (diffMin > 0 && diffMin < 60) return `Hace ${diffMin} min`;
  if (diffMin >= 60 && diffMin < 1440) return `Hace ${Math.floor(diffMin / 60)} h`;
  return d.toLocaleDateString("es-MX", {
    day: "2-digit",
    month: "short",
    year: "numeric",
  });
}

export function splitParentDir(fullPath: string): string {
  const idx = Math.max(fullPath.lastIndexOf("\\"), fullPath.lastIndexOf("/"));
  if (idx <= 0) return fullPath;
  return fullPath.slice(0, idx);
}

export function getExtension(name: string, isDir: boolean): string {
  if (isDir) return "";
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

export interface HighlightSegment {
  text: string;
  match: boolean;
}

export function splitHighlightParts(name: string, rawQuery: string): HighlightSegment[] {
  const terms = rawQuery
    .split(/\s+/)
    .map((t) => t.trim().replace(/^["~!]+|["]+$/g, ""))
    .filter(
      (t) =>
        t.length >= 2 &&
        !t.includes(":") &&
        t !== "|" &&
        !t.startsWith("*.")
    );

  if (terms.length === 0) {
    return [{ text: name, match: false }];
  }

  const needle = terms[0].toLowerCase();
  const lower = name.toLowerCase();
  const idx = lower.indexOf(needle);
  if (idx < 0) {
    return [{ text: name, match: false }];
  }

  const out: HighlightSegment[] = [];
  if (idx > 0) {
    out.push({ text: name.slice(0, idx), match: false });
  }
  out.push({ text: name.slice(idx, idx + needle.length), match: true });
  if (idx + needle.length < name.length) {
    out.push({ text: name.slice(idx + needle.length), match: false });
  }
  return out;
}
