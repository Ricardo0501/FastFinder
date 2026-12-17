import { useEffect, useState } from "react";
import {
  Archive,
  Calendar,
  Copy,
  ExternalLink,
  FileCode2,
  FileText,
  Folder,
  FolderOpen,
  HardDrive,
  Loader2,
  Sparkles,
  Terminal,
} from "lucide-react";
import { previewFile } from "../api";
import type { PreviewPayload, SearchHit } from "../types";
import { formatBytes, formatDate, getExtension, splitParentDir } from "../utils/format";
import { FileIcon } from "./FileIcon";

interface InspectorPaneProps {
  hit: SearchHit | null;
  onOpen: (hit: SearchHit) => void;
  onReveal: (hit: SearchHit) => void;
  onCopyPath: (hit: SearchHit) => void;
  onOpenTerminal: (hit: SearchHit) => void;
}

export function InspectorPane({
  hit,
  onOpen,
  onReveal,
  onCopyPath,
  onOpenTerminal,
}: InspectorPaneProps) {
  const [preview, setPreview] = useState<PreviewPayload | null>(null);
  const [loading, setLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [copiedText, setCopiedText] = useState(false);

  const hitPath = hit?.path ?? null;

  useEffect(() => {
    if (!hitPath) {
      setPreview(null);
      setLoading(false);
      setPreviewError(null);
      return;
    }

    let active = true;
    setLoading(true);
    setPreviewError(null);
    setCopiedText(false);

    const timer = window.setTimeout(() => {
      void previewFile(hitPath)
        .then((res) => {
          if (active) {
            setPreview(res);
          }
        })
        .catch((err) => {
          if (active) {
            setPreview(null);
            setPreviewError(String(err));
          }
        })
        .finally(() => {
          if (active) {
            setLoading(false);
          }
        });
    }, 60);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [hitPath]);

  if (!hit) {
    return (
      <aside className="w-80 border-l border-white/[0.07] bg-white/[0.015] p-4 flex flex-col items-center justify-center text-center text-zinc-500 shrink-0">
        <Sparkles className="w-7 h-7 text-zinc-700 mb-2" />
        <p className="text-xs text-zinc-400">Selecciona un archivo o carpeta</p>
        <p className="text-[11px] text-zinc-600 mt-1">
          Quick Preview instantáneo de código, imágenes, ZIP, PDF y carpetas.
        </p>
      </aside>
    );
  }

  const ext = getExtension(hit.name, hit.is_dir);

  const handleCopyPreviewContent = (text: string) => {
    void navigator.clipboard.writeText(text);
    setCopiedText(true);
    window.setTimeout(() => setCopiedText(false), 1600);
  };

  return (
    <aside className="w-80 border-l border-white/[0.07] bg-white/[0.015] p-3.5 flex flex-col justify-between gap-3 overflow-y-auto shrink-0">
      <div className="space-y-3 min-h-0 flex-1 flex flex-col">
        {/* Compact Header */}
        <div className="rounded-xl bg-white/[0.03] border border-white/[0.08] p-2.5 flex items-center gap-2.5 shrink-0">
          <div className="w-9 h-9 rounded-xl bg-white/[0.04] border border-white/[0.08] flex items-center justify-center shrink-0">
            <FileIcon name={hit.name} isDir={hit.is_dir} className="w-5 h-5" />
          </div>
          <div className="min-w-0 flex-1">
            <p className="text-xs font-semibold text-zinc-100 truncate" title={hit.name}>
              {hit.name}
            </p>
            <p className="text-[10px] text-cyan-300/90 uppercase tracking-wider">
              {hit.is_dir ? "Carpeta" : ext ? `.${ext}` : "Archivo"}
            </p>
          </div>
        </div>

        {/* Live Quick Preview Body */}
        <div className="rounded-xl bg-black/30 border border-white/[0.07] p-2.5 flex-1 min-h-[160px] flex flex-col overflow-hidden">
          {loading && !preview ? (
            <div className="flex-1 flex items-center justify-center gap-2 text-xs text-zinc-400">
              <Loader2 className="w-4 h-4 animate-spin text-cyan-400" />
              <span>Cargando vista previa...</span>
            </div>
          ) : previewError ? (
            <div className="flex-1 flex items-center justify-center text-center text-[11px] text-zinc-500 px-2">
              {previewError}
            </div>
          ) : preview?.kind === "text" ? (
            <div className="flex-1 flex flex-col min-h-0">
              <div className="flex items-center justify-between pb-1.5 mb-1.5 border-b border-white/[0.06] shrink-0">
                <span className="flex items-center gap-1 text-[10px] font-medium uppercase tracking-wider text-cyan-300">
                  <FileCode2 className="w-3 h-3" />
                  {preview.language} · {preview.total_lines} líneas
                  {preview.truncated ? " (64 KB)" : ""}
                </span>
                <button
                  type="button"
                  onClick={() => handleCopyPreviewContent(preview.content)}
                  className="text-[10px] text-zinc-400 hover:text-white cursor-pointer"
                >
                  {copiedText ? "Copiado" : "Copiar"}
                </button>
              </div>
              <pre className="flex-1 overflow-auto text-[11px] leading-relaxed font-mono text-zinc-300 whitespace-pre-wrap break-words">
                {preview.content || "(archivo vacío)"}
              </pre>
            </div>
          ) : preview?.kind === "image" ? (
            <div className="flex-1 flex flex-col items-center justify-center gap-2 overflow-hidden">
              <img
                src={preview.data_uri}
                alt={hit.name}
                className="max-h-48 max-w-full rounded-lg object-contain border border-white/[0.08]"
              />
              <span className="text-[10px] font-mono text-zinc-400">
                {preview.width && preview.height
                  ? `${preview.width} × ${preview.height} px · `
                  : ""}
                {formatBytes(preview.byte_size)}
              </span>
            </div>
          ) : preview?.kind === "archive" ? (
            <div className="flex-1 flex flex-col min-h-0">
              <div className="flex items-center justify-between pb-1.5 mb-1.5 border-b border-white/[0.06] shrink-0 text-[10px] text-orange-300">
                <span className="flex items-center gap-1 font-medium">
                  <Archive className="w-3 h-3" />
                  {preview.format} · {preview.total_entries} elementos
                </span>
                <span className="font-mono text-zinc-400">
                  {formatBytes(preview.total_uncompressed)}
                </span>
              </div>
              <div className="flex-1 overflow-y-auto space-y-1 pr-1">
                {preview.entries.map((entry, idx) => (
                  <div
                    key={`${entry.name}-${idx}`}
                    className="flex items-center justify-between gap-2 text-[11px] text-zinc-300"
                  >
                    <span className="truncate font-mono">{entry.name}</span>
                    <span className="text-[10px] font-mono text-zinc-500 shrink-0">
                      {entry.is_dir ? "dir" : formatBytes(entry.uncompressed_size)}
                    </span>
                  </div>
                ))}
                {preview.truncated && (
                  <p className="text-[10px] text-zinc-500 pt-1">
                    Mostrando primeros 150 elementos...
                  </p>
                )}
              </div>
            </div>
          ) : preview?.kind === "folder" ? (
            <div className="flex-1 flex flex-col min-h-0">
              <div className="flex items-center justify-between pb-1.5 mb-1.5 border-b border-white/[0.06] shrink-0 text-[10px] text-amber-300">
                <span>
                  {preview.direct_dirs} carpetas · {preview.direct_files} archivos
                </span>
                <span className="font-mono text-zinc-400">
                  {formatBytes(preview.immediate_bytes)}
                </span>
              </div>
              <div className="flex-1 overflow-y-auto space-y-1 pr-1">
                {preview.top_children.length === 0 ? (
                  <p className="text-[11px] text-zinc-500">Carpeta vacía</p>
                ) : (
                  preview.top_children.map((ch, idx) => (
                    <div
                      key={`${ch.name}-${idx}`}
                      className="flex items-center justify-between gap-2 text-[11px] text-zinc-300"
                    >
                      <span className="flex items-center gap-1.5 truncate">
                        {ch.is_dir ? (
                          <Folder className="w-3 h-3 text-amber-400 shrink-0" />
                        ) : (
                          <FileText className="w-3 h-3 text-zinc-400 shrink-0" />
                        )}
                        <span className="truncate">{ch.name}</span>
                      </span>
                      <span className="text-[10px] font-mono text-zinc-500 shrink-0">
                        {ch.is_dir ? "dir" : formatBytes(ch.size)}
                      </span>
                    </div>
                  ))
                )}
              </div>
            </div>
          ) : preview?.kind === "pdf" ? (
            <div className="flex-1 flex flex-col items-center justify-center text-center gap-1.5">
              <FileText className="w-7 h-7 text-blue-400" />
              <p className="text-xs font-medium text-zinc-200">
                Documento PDF v{preview.version}
              </p>
              <p className="text-[11px] font-mono text-zinc-400">
                {formatBytes(preview.byte_size)}
              </p>
            </div>
          ) : preview?.kind === "binary" ? (
            <div className="flex-1 flex flex-col min-h-0">
              <span className="text-[10px] text-zinc-400 pb-1 mb-1 border-b border-white/[0.06] shrink-0">
                Hex Dump (primeros 256 B)
              </span>
              <pre className="flex-1 overflow-auto text-[10px] leading-relaxed font-mono text-zinc-400">
                {preview.hex_preview}
              </pre>
            </div>
          ) : preview?.kind === "unsupported" ? (
            <div className="flex-1 flex items-center justify-center text-center text-[11px] text-zinc-500 px-2">
              {preview.reason}
            </div>
          ) : null}
        </div>

        {/* Metadata Rows */}
        <div className="space-y-1.5 text-[11px] shrink-0">
          <div className="flex items-center justify-between py-1 border-b border-white/[0.06]">
            <span className="flex items-center gap-1.5 text-zinc-400">
              <HardDrive className="w-3 h-3" />
              Tamaño
            </span>
            <span className="text-zinc-200 font-mono">
              {formatBytes(hit.size, hit.is_dir)}
            </span>
          </div>

          <div className="flex items-center justify-between py-1 border-b border-white/[0.06]">
            <span className="flex items-center gap-1.5 text-zinc-400">
              <Calendar className="w-3 h-3" />
              Modificado
            </span>
            <span className="text-zinc-200">{formatDate(hit.mtime_secs)}</span>
          </div>

          <p
            className="text-[10px] text-zinc-400 font-mono truncate bg-white/[0.03] border border-white/[0.06] rounded-lg px-2 py-1.5"
            title={splitParentDir(hit.path)}
          >
            {splitParentDir(hit.path)}
          </p>
        </div>
      </div>

      {/* Quick Actions */}
      <div className="space-y-1.5 shrink-0">
        <button
          type="button"
          onClick={() => onOpen(hit)}
          className="w-full flex items-center justify-center gap-2 py-1.5 rounded-lg bg-cyan-500/20 hover:bg-cyan-500/30 border border-cyan-400/40 text-xs font-medium text-cyan-100 transition-colors cursor-pointer"
        >
          <ExternalLink className="w-3.5 h-3.5" />
          <span>Abrir</span>
        </button>

        <div className="grid grid-cols-3 gap-1.5">
          <button
            type="button"
            onClick={() => onReveal(hit)}
            className="flex items-center justify-center gap-1 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-[11px] text-zinc-200 transition-colors cursor-pointer"
          >
            <FolderOpen className="w-3 h-3 text-amber-400" />
            <span>Carpeta</span>
          </button>

          <button
            type="button"
            onClick={() => onCopyPath(hit)}
            className="flex items-center justify-center gap-1 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-[11px] text-zinc-200 transition-colors cursor-pointer"
          >
            <Copy className="w-3 h-3 text-zinc-400" />
            <span>Ruta</span>
          </button>

          <button
            type="button"
            onClick={() => onOpenTerminal(hit)}
            className="flex items-center justify-center gap-1 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-[11px] text-zinc-200 transition-colors cursor-pointer"
          >
            <Terminal className="w-3 h-3 text-emerald-400" />
            <span>CLI</span>
          </button>
        </div>
      </div>
    </aside>
  );
}
