import {
  Calendar,
  Copy,
  ExternalLink,
  FolderOpen,
  HardDrive,
  Sparkles,
  Terminal,
} from "lucide-react";
import type { SearchHit } from "../types";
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
  if (!hit) {
    return (
      <aside className="w-72 border-l border-white/[0.07] bg-white/[0.015] p-4 flex flex-col items-center justify-center text-center text-zinc-500 shrink-0">
        <Sparkles className="w-7 h-7 text-zinc-700 mb-2" />
        <p className="text-xs text-zinc-400">Selecciona un archivo o carpeta</p>
        <p className="text-[11px] text-zinc-600 mt-1">
          Aquí verás sus metadatos y en Fase 4 la vista previa instantánea.
        </p>
      </aside>
    );
  }

  const ext = getExtension(hit.name, hit.is_dir);

  return (
    <aside className="w-72 border-l border-white/[0.07] bg-white/[0.015] p-4 flex flex-col justify-between gap-4 overflow-y-auto shrink-0">
      <div className="space-y-4">
        {/* Visual Hero Card */}
        <div className="rounded-xl bg-white/[0.03] border border-white/[0.08] p-4 flex flex-col items-center text-center gap-2.5">
          <div className="w-14 h-14 rounded-2xl bg-white/[0.04] border border-white/[0.08] flex items-center justify-center">
            <FileIcon name={hit.name} isDir={hit.is_dir} className="w-7 h-7" />
          </div>
          <div className="w-full min-w-0">
            <p className="text-sm font-semibold text-zinc-100 break-words">
              {hit.name}
            </p>
            <p className="text-[11px] text-cyan-300/90 mt-0.5 uppercase tracking-wider">
              {hit.is_dir ? "Carpeta" : ext ? `.${ext}` : "Archivo"}
            </p>
          </div>
        </div>

        {/* Metadata Rows */}
        <div className="space-y-2 text-xs">
          <div className="flex items-center justify-between py-1.5 border-b border-white/[0.06]">
            <span className="flex items-center gap-1.5 text-zinc-400">
              <HardDrive className="w-3.5 h-3.5" />
              Tamaño
            </span>
            <span className="text-zinc-200 font-mono">
              {formatBytes(hit.size, hit.is_dir)}
            </span>
          </div>

          <div className="flex items-center justify-between py-1.5 border-b border-white/[0.06]">
            <span className="flex items-center gap-1.5 text-zinc-400">
              <Calendar className="w-3.5 h-3.5" />
              Modificado
            </span>
            <span className="text-zinc-200">{formatDate(hit.mtime_secs)}</span>
          </div>

          <div className="pt-1 space-y-1">
            <span className="text-[11px] text-zinc-400">Ubicación</span>
            <p className="text-[11px] text-zinc-300 font-mono break-all bg-white/[0.03] border border-white/[0.06] rounded-lg p-2">
              {splitParentDir(hit.path)}
            </p>
          </div>
        </div>
      </div>

      {/* Quick Actions */}
      <div className="space-y-1.5">
        <button
          type="button"
          onClick={() => onOpen(hit)}
          className="w-full flex items-center justify-center gap-2 py-2 rounded-lg bg-cyan-500/20 hover:bg-cyan-500/30 border border-cyan-400/40 text-xs font-medium text-cyan-100 transition-colors cursor-pointer"
        >
          <ExternalLink className="w-3.5 h-3.5" />
          <span>Abrir</span>
        </button>

        <div className="grid grid-cols-2 gap-1.5">
          <button
            type="button"
            onClick={() => onReveal(hit)}
            className="flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-[11px] text-zinc-200 transition-colors cursor-pointer"
          >
            <FolderOpen className="w-3.5 h-3.5 text-amber-400" />
            <span>Carpeta</span>
          </button>

          <button
            type="button"
            onClick={() => onCopyPath(hit)}
            className="flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-[11px] text-zinc-200 transition-colors cursor-pointer"
          >
            <Copy className="w-3.5 h-3.5 text-zinc-400" />
            <span>Copiar ruta</span>
          </button>
        </div>

        <button
          type="button"
          onClick={() => onOpenTerminal(hit)}
          className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] border border-white/[0.07] text-[11px] text-zinc-300 transition-colors cursor-pointer"
        >
          <Terminal className="w-3.5 h-3.5 text-emerald-400" />
          <span>Abrir terminal aquí</span>
        </button>
      </div>
    </aside>
  );
}
