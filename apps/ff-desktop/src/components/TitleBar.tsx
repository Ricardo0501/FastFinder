import {
  LayoutGrid,
  Maximize2,
  Minimize2,
  PanelRight,
  Search,
  Sparkles,
  X,
} from "lucide-react";
import type { IndexStatus, UiMode } from "../types";

interface TitleBarProps {
  mode: UiMode;
  status: IndexStatus | null;
  inspectorOpen: boolean;
  onToggleMode: () => void;
  onToggleInspector: () => void;
  onMinimize: () => void;
  onToggleMaximize: () => void;
  onHide: () => void;
}

export function TitleBar({
  mode,
  status,
  inspectorOpen,
  onToggleMode,
  onToggleInspector,
  onMinimize,
  onToggleMaximize,
  onHide,
}: TitleBarProps) {
  const isIndexing = status?.indexing ?? true;
  const totalLabel = status ? status.total_entries.toLocaleString("es-MX") : "...";

  return (
    <header
      data-tauri-drag-region
      className="h-10 px-3 flex items-center justify-between border-b border-white/[0.07] bg-white/[0.02] shrink-0"
    >
      <div data-tauri-drag-region className="flex items-center gap-2.5 min-w-0">
        <div className="w-6 h-6 rounded-lg bg-gradient-to-br from-cyan-400/30 to-indigo-500/40 border border-cyan-400/40 flex items-center justify-center shadow-[0_0_12px_rgba(34,211,238,0.2)]">
          <Search className="w-3.5 h-3.5 text-cyan-300" />
        </div>
        <span data-tauri-drag-region className="text-xs font-semibold tracking-wide text-zinc-100">
          FastFinder
        </span>

        <div
          className="hidden sm:flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-white/[0.04] border border-white/[0.07] text-[11px] text-zinc-400"
          title={status?.backend ?? "Iniciando motor"}
        >
          <span
            className={`w-1.5 h-1.5 rounded-full ${
              isIndexing
                ? "bg-amber-400 animate-pulse"
                : status?.error
                  ? "bg-rose-400"
                  : "bg-emerald-400"
            }`}
          />
          <span className="truncate max-w-[200px]">
            {isIndexing ? "Indexando..." : `${totalLabel} elementos`}
          </span>
          {status?.is_mmap && !isIndexing && (
            <span className="text-[10px] text-cyan-300/90 font-medium">mmap</span>
          )}
        </div>
      </div>

      <div className="flex items-center gap-1">
        <button
          type="button"
          onClick={onToggleMode}
          className="flex items-center gap-1.5 px-2.5 py-1 rounded-md text-[11px] font-medium text-zinc-300 hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
          title="Cambiar entre Launcher flotante y Power Explorer (Tab)"
        >
          {mode === "launcher" ? (
            <>
              <LayoutGrid className="w-3.5 h-3.5 text-cyan-400" />
              <span>Explorer</span>
            </>
          ) : (
            <>
              <Sparkles className="w-3.5 h-3.5 text-cyan-400" />
              <span>Launcher</span>
            </>
          )}
        </button>

        {mode === "explorer" && (
          <button
            type="button"
            onClick={onToggleInspector}
            className={`p-1.5 rounded-md transition-colors cursor-pointer ${
              inspectorOpen
                ? "bg-cyan-500/20 text-cyan-300"
                : "text-zinc-400 hover:text-white hover:bg-white/[0.08]"
            }`}
            title="Panel Inspector (Alt+P)"
          >
            <PanelRight className="w-3.5 h-3.5" />
          </button>
        )}

        <div className="w-px h-4 bg-white/[0.08] mx-1" />

        <button
          type="button"
          onClick={onMinimize}
          className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
          title="Minimizar"
        >
          <Minimize2 className="w-3.5 h-3.5" />
        </button>

        {mode === "explorer" && (
          <button
            type="button"
            onClick={onToggleMaximize}
            className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
            title="Maximizar / Restaurar"
          >
            <Maximize2 className="w-3.5 h-3.5" />
          </button>
        )}

        <button
          type="button"
          onClick={onHide}
          className="p-1.5 rounded-md text-zinc-400 hover:text-rose-300 hover:bg-rose-500/15 transition-colors cursor-pointer"
          title="Ocultar al tray (Esc / Alt+Space)"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
}
