import { useEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Copy,
  ExternalLink,
  FolderOpen,
  SearchX,
  Terminal,
} from "lucide-react";
import type { SearchHit } from "../types";
import {
  formatBytes,
  formatDate,
  splitHighlightParts,
  splitParentDir,
} from "../utils/format";
import { FileIcon } from "./FileIcon";

interface ResultsListProps {
  query: string;
  totalHits: number;
  itemsByIndex: Record<number, SearchHit>;
  selectedIndex: number;
  compact: boolean;
  onSelectIndex: (idx: number) => void;
  onRequestRange: (start: number, count: number) => void;
  onOpen: (hit: SearchHit) => void;
  onReveal: (hit: SearchHit) => void;
  onCopyPath: (hit: SearchHit) => void;
  onCopyName: (hit: SearchHit) => void;
  onOpenTerminal: (hit: SearchHit) => void;
}

interface ContextMenuState {
  x: number;
  y: number;
  hit: SearchHit;
}

export function ResultsList({
  query,
  totalHits,
  itemsByIndex,
  selectedIndex,
  compact,
  onSelectIndex,
  onRequestRange,
  onOpen,
  onReveal,
  onCopyPath,
  onCopyName,
  onOpenTerminal,
}: ResultsListProps) {
  const parentRef = useRef<HTMLDivElement | null>(null);
  const [ctxMenu, setCtxMenu] = useState<ContextMenuState | null>(null);

  const hasContentQuery =
    query.toLowerCase().includes("content:") || query.toLowerCase().includes("contenido:");
  const rowHeight = hasContentQuery ? 60 : compact ? 46 : 42;

  const virtualizer = useVirtualizer({
    count: totalHits,
    getScrollElement: () => parentRef.current,
    estimateSize: () => rowHeight,
    overscan: 14,
  });

  const virtualItems = virtualizer.getVirtualItems();

  // Keep selected item in view during keyboard navigation.
  useEffect(() => {
    if (selectedIndex >= 0 && selectedIndex < totalHits) {
      virtualizer.scrollToIndex(selectedIndex, { align: "auto" });
    }
  }, [selectedIndex, totalHits, virtualizer]);

  // Trigger windowed IPC fetch whenever virtual window shows unloaded rows.
  useEffect(() => {
    if (virtualItems.length === 0) return;
    let firstMissing = -1;
    let lastMissing = -1;
    for (const v of virtualItems) {
      if (!itemsByIndex[v.index]) {
        if (firstMissing === -1) firstMissing = v.index;
        lastMissing = v.index;
      }
    }
    if (firstMissing !== -1) {
      const pageStart = Math.max(0, Math.floor(firstMissing / 120) * 120);
      const count = Math.max(180, lastMissing - pageStart + 60);
      onRequestRange(pageStart, count);
    }
  }, [virtualItems, itemsByIndex, onRequestRange]);

  // Close context menu on outside click.
  useEffect(() => {
    if (!ctxMenu) return;
    const close = () => setCtxMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, [ctxMenu]);

  if (totalHits === 0) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center text-center px-6 text-zinc-500 gap-2">
        <SearchX className="w-9 h-9 text-zinc-600" />
        <p className="text-sm font-medium text-zinc-300">
          Sin resultados para esta consulta
        </p>
        <p className="text-xs text-zinc-500 max-w-md">
          Prueba con otra palabra, usa <code className="text-cyan-400">~fuzzy</code>, o limpia
          algún filtro activo.
        </p>
      </div>
    );
  }

  return (
    <div ref={parentRef} className="flex-1 overflow-y-auto relative">
      <div
        style={{
          height: `${virtualizer.getTotalSize()}px`,
          width: "100%",
          position: "relative",
        }}
      >
        {virtualItems.map((vRow) => {
          const hit = itemsByIndex[vRow.index];
          const isSelected = vRow.index === selectedIndex;

          return (
            <div
              key={vRow.key}
              style={{
                position: "absolute",
                top: 0,
                left: 0,
                width: "100%",
                height: `${vRow.size}px`,
                transform: `translateY(${vRow.start}px)`,
              }}
              className="px-2 py-0.5"
            >
              {hit ? (
                <div
                  onClick={() => onSelectIndex(vRow.index)}
                  onDoubleClick={() => onOpen(hit)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    onSelectIndex(vRow.index);
                    setCtxMenu({ x: e.clientX, y: e.clientY, hit });
                  }}
                  className={`h-full px-2.5 rounded-lg flex items-center justify-between gap-3 cursor-pointer transition-colors border ${
                    isSelected
                      ? "bg-cyan-500/15 border-cyan-400/35 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
                      : "border-transparent hover:bg-white/[0.04]"
                  }`}
                >
                  <div className="flex items-center gap-2.5 min-w-0 flex-1">
                    <FileIcon name={hit.name} isDir={hit.is_dir} className="w-4.5 h-4.5" />
                    <div className="min-w-0 flex-1">
                      <div className="text-[13px] font-medium text-zinc-100 truncate">
                        {splitHighlightParts(hit.name, query).map((seg, i) =>
                          seg.match ? (
                            <span
                              key={i}
                              className="text-cyan-300 bg-cyan-400/15 rounded px-0.5 font-semibold"
                            >
                              {seg.text}
                            </span>
                          ) : (
                            <span key={i}>{seg.text}</span>
                          )
                        )}
                      </div>
                      <div className="text-[11px] text-zinc-500 truncate">
                        {splitParentDir(hit.path)}
                      </div>
                      {hit.snippet && (
                        <div className="text-[11px] font-mono text-cyan-300/90 truncate mt-0.5">
                          {hit.snippet}
                        </div>
                      )}
                    </div>
                  </div>

                  <div className="flex items-center gap-4 shrink-0 text-[11px] font-mono text-zinc-400">
                    <span className="w-20 text-right">
                      {formatBytes(hit.size, hit.is_dir)}
                    </span>
                    {!compact && (
                      <span className="hidden md:inline-block w-24 text-right text-zinc-500">
                        {formatDate(hit.mtime_secs)}
                      </span>
                    )}
                  </div>
                </div>
              ) : (
                <div className="h-full px-2.5 rounded-lg flex items-center gap-2.5 animate-pulse">
                  <div className="w-4 h-4 rounded bg-white/[0.08]" />
                  <div className="h-3 w-48 rounded bg-white/[0.06]" />
                </div>
              )}
            </div>
          );
        })}
      </div>

      {/* Context Menu */}
      {ctxMenu && (
        <div
          style={{
            top: Math.min(ctxMenu.y, window.innerHeight - 190),
            left: Math.min(ctxMenu.x, window.innerWidth - 220),
          }}
          className="fixed z-50 w-52 rounded-xl bg-zinc-900/95 backdrop-blur-xl border border-white/[0.12] shadow-2xl p-1.5 text-xs text-zinc-200"
        >
          <button
            type="button"
            onClick={() => onOpen(ctxMenu.hit)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-cyan-500/20 hover:text-white cursor-pointer"
          >
            <ExternalLink className="w-3.5 h-3.5 text-cyan-400" />
            <span>Abrir</span>
          </button>
          <button
            type="button"
            onClick={() => onReveal(ctxMenu.hit)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-white/[0.08] cursor-pointer"
          >
            <FolderOpen className="w-3.5 h-3.5 text-amber-400" />
            <span>Mostrar en Explorador</span>
          </button>
          <button
            type="button"
            onClick={() => onOpenTerminal(ctxMenu.hit)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-white/[0.08] cursor-pointer"
          >
            <Terminal className="w-3.5 h-3.5 text-emerald-400" />
            <span>Abrir terminal aquí</span>
          </button>
          <div className="my-1 border-t border-white/[0.08]" />
          <button
            type="button"
            onClick={() => onCopyPath(ctxMenu.hit)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-white/[0.08] cursor-pointer"
          >
            <Copy className="w-3.5 h-3.5 text-zinc-400" />
            <span>Copiar ruta completa</span>
          </button>
          <button
            type="button"
            onClick={() => onCopyName(ctxMenu.hit)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-white/[0.08] cursor-pointer"
          >
            <Copy className="w-3.5 h-3.5 text-zinc-400" />
            <span>Copiar nombre</span>
          </button>
        </div>
      )}
    </div>
  );
}
