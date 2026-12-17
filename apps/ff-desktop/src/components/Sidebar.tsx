import { useState } from "react";
import {
  Cpu,
  FolderSearch,
  HardDrive,
  Layers,
  PieChart,
  RefreshCw,
  Search,
  ShieldCheck,
  Sparkles,
} from "lucide-react";
import type { ActiveView, IndexStatus, VolumeInfo } from "../types";
import { formatBytes } from "../utils/format";

interface SidebarProps {
  activeView: ActiveView;
  status: IndexStatus | null;
  volumes: VolumeInfo[];
  onChangeView: (view: ActiveView) => void;
  onApplyFilterQuery: (q: string) => void;
  onRescan: (path?: string, drive?: string) => void;
}

const SMART_PRESETS = [
  { label: "Todo el índice", query: "" },
  { label: "Archivos Gigantes (>100 MB)", query: "size:>100mb" },
  { label: "Modificados Hoy", query: "dm:today" },
  { label: "Últimos 7 días", query: "dm:last7d" },
  { label: "Código Rust / TS", query: "ext:rs;ts;tsx" },
  { label: "PDFs y Docs", query: "ext:pdf;docx;md" },
];

export function Sidebar({
  activeView,
  status,
  volumes,
  onChangeView,
  onApplyFilterQuery,
  onRescan,
}: SidebarProps) {
  const [customPath, setCustomPath] = useState("");

  const handleCustomSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = customPath.trim();
    if (!trimmed) return;
    onRescan(trimmed, undefined);
  };

  return (
    <aside className="w-60 border-r border-white/[0.07] bg-white/[0.015] p-3 flex flex-col justify-between gap-4 overflow-y-auto shrink-0">
      <div className="space-y-4">
        {/* Main Mode Tabs */}
        <div className="space-y-1">
          <button
            type="button"
            onClick={() => onChangeView("search")}
            className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-xs font-medium transition-colors cursor-pointer ${
              activeView === "search"
                ? "bg-cyan-500/20 text-cyan-200 border border-cyan-400/40"
                : "text-zinc-300 hover:text-white hover:bg-white/[0.06] border border-transparent"
            }`}
          >
            <Search className="w-3.5 h-3.5 text-cyan-400" />
            <span>Buscador Instantáneo</span>
          </button>

          <button
            type="button"
            onClick={() => onChangeView("storage")}
            className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-xs font-medium transition-colors cursor-pointer ${
              activeView === "storage"
                ? "bg-cyan-500/20 text-cyan-200 border border-cyan-400/40"
                : "text-zinc-300 hover:text-white hover:bg-white/[0.06] border border-transparent"
            }`}
          >
            <PieChart className="w-3.5 h-3.5 text-purple-400" />
            <span>Espacio en Disco</span>
          </button>

          <button
            type="button"
            onClick={() => onChangeView("duplicates")}
            className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-xs font-medium transition-colors cursor-pointer ${
              activeView === "duplicates"
                ? "bg-cyan-500/20 text-cyan-200 border border-cyan-400/40"
                : "text-zinc-300 hover:text-white hover:bg-white/[0.06] border border-transparent"
            }`}
          >
            <Layers className="w-3.5 h-3.5 text-amber-400" />
            <span>Duplicados BLAKE3</span>
          </button>
        </div>

        {/* Smart Views */}
        <div>
          <div className="flex items-center gap-1.5 px-2 mb-1.5 text-[10px] font-semibold uppercase tracking-wider text-zinc-500">
            <Sparkles className="w-3 h-3 text-cyan-400" />
            <span>Vistas Inteligentes</span>
          </div>
          <div className="space-y-0.5">
            {SMART_PRESETS.map((preset) => (
              <button
                key={preset.label}
                type="button"
                onClick={() => {
                  onChangeView("search");
                  onApplyFilterQuery(preset.query);
                }}
                className="w-full text-left px-2.5 py-1.5 rounded-lg text-xs text-zinc-300 hover:text-white hover:bg-white/[0.06] transition-colors cursor-pointer truncate"
              >
                {preset.label}
              </button>
            ))}
          </div>
        </div>

        {/* Volumes */}
        <div>
          <div className="flex items-center gap-1.5 px-2 mb-1.5 text-[10px] font-semibold uppercase tracking-wider text-zinc-500">
            <HardDrive className="w-3 h-3 text-indigo-400" />
            <span>Volúmenes y Alcance</span>
          </div>
          <div className="space-y-1">
            {volumes.map((v) => {
              const driveLetter = v.root_path.slice(0, 1);
              return (
                <button
                  key={v.root_path}
                  type="button"
                  onClick={() =>
                    onRescan(v.root_path, v.is_ntfs ? driveLetter : undefined)
                  }
                  disabled={status?.indexing}
                  className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-xs text-zinc-300 hover:text-white hover:bg-white/[0.06] disabled:opacity-50 transition-colors cursor-pointer"
                  title={
                    v.is_ntfs
                      ? `Indexar disco ${v.root_path} (intenta NTFS MFT o fallback paralelo)`
                      : `Indexar ${v.root_path}`
                  }
                >
                  <span className="truncate font-medium">
                    {v.root_path} {v.label ? `(${v.label})` : ""}
                  </span>
                  <span className="text-[10px] px-1.5 py-0.5 rounded bg-white/[0.06] text-zinc-400">
                    {v.fs_type}
                  </span>
                </button>
              );
            })}
          </div>

          <form onSubmit={handleCustomSubmit} className="mt-2.5 space-y-1.5">
            <div className="flex items-center gap-1.5 bg-white/[0.04] border border-white/[0.08] rounded-lg px-2 py-1">
              <FolderSearch className="w-3.5 h-3.5 text-zinc-500 shrink-0" />
              <input
                type="text"
                value={customPath}
                onChange={(e) => setCustomPath(e.target.value)}
                placeholder="Carpeta (ej. C:\Proyectos)"
                className="w-full bg-transparent text-[11px] text-zinc-200 placeholder:text-zinc-600 focus:outline-none"
              />
            </div>
            <button
              type="submit"
              disabled={!customPath.trim() || status?.indexing}
              className="w-full py-1 rounded-lg bg-white/[0.06] hover:bg-white/[0.1] disabled:opacity-40 text-[11px] font-medium text-zinc-200 transition-colors cursor-pointer"
            >
              Cambiar carpeta indexada
            </button>
          </form>
        </div>
      </div>

      {/* Live Engine Telemetry */}
      <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-2.5 space-y-2">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-1.5 text-[11px] font-semibold text-zinc-200">
            <Cpu className="w-3.5 h-3.5 text-cyan-400" />
            <span>Motor Rust</span>
          </div>
          <button
            type="button"
            onClick={() => onRescan(status?.root_path, undefined)}
            disabled={status?.indexing}
            className="p-1 rounded hover:bg-white/[0.08] text-zinc-400 hover:text-white disabled:opacity-40 transition-colors cursor-pointer"
            title="Re-escanear alcance actual"
          >
            <RefreshCw
              className={`w-3 h-3 ${status?.indexing ? "animate-spin text-cyan-400" : ""}`}
            />
          </button>
        </div>

        <div className="space-y-1 text-[11px] text-zinc-400">
          <div className="flex justify-between">
            <span>Entradas:</span>
            <span className="text-zinc-200 font-mono">
              {status ? status.total_entries.toLocaleString("es-MX") : "—"}
            </span>
          </div>
          <div className="flex justify-between">
            <span>RAM SoA:</span>
            <span className="text-zinc-200 font-mono">
              {status ? formatBytes(status.memory_bytes) : "—"}
            </span>
          </div>
          <div className="flex justify-between">
            <span>Deltas en vivo:</span>
            <span className="text-emerald-300 font-mono">
              +{status?.delta_count ?? 0}
            </span>
          </div>
          <div className="pt-1 border-t border-white/[0.06] flex items-center gap-1 text-[10px] text-zinc-500 truncate">
            <ShieldCheck className="w-3 h-3 text-emerald-400 shrink-0" />
            <span className="truncate" title={status?.root_path}>
              {status?.root_path || "Cargando..."}
            </span>
          </div>
          {status?.error && (
            <p className="text-[10px] text-amber-300/90 leading-snug pt-0.5">
              {status.error}
            </p>
          )}
        </div>
      </div>
    </aside>
  );
}
