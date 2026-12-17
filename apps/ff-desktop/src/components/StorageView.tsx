import { useEffect, useState } from "react";
import {
  ExternalLink,
  Folder,
  FolderOpen,
  HardDrive,
  Loader2,
  PieChart,
  RefreshCw,
  Search,
} from "lucide-react";
import { analyzeStorage } from "../api";
import type { StorageReport } from "../types";
import { formatBytes, splitParentDir } from "../utils/format";

interface StorageViewProps {
  onFilterFolder: (folderPath: string) => void;
  onOpenPath: (path: string) => void;
  onRevealPath: (path: string) => void;
}

const CAT_COLORS: Record<string, string> = {
  Video: "bg-purple-500",
  Imágenes: "bg-pink-500",
  Código: "bg-cyan-400",
  Documentos: "bg-blue-500",
  Comprimidos: "bg-orange-400",
  Audio: "bg-emerald-400",
  Ejecutables: "bg-sky-400",
  Otros: "bg-zinc-500",
};

export function StorageView({
  onFilterFolder,
  onOpenPath,
  onRevealPath,
}: StorageViewProps) {
  const [report, setReport] = useState<StorageReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = () => {
    setLoading(true);
    setError(null);
    void analyzeStorage()
      .then(setReport)
      .catch((e) => setError(String(e)))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    load();
  }, []);

  if (loading && !report) {
    return (
      <div className="flex-1 flex items-center justify-center gap-2 text-sm text-zinc-400">
        <Loader2 className="w-5 h-5 animate-spin text-cyan-400" />
        <span>Analizando árbol SoA en memoria...</span>
      </div>
    );
  }

  if (error) {
    return (
      <div className="flex-1 flex items-center justify-center text-sm text-rose-300 px-6">
        Error al analizar espacio: {error}
      </div>
    );
  }

  if (!report) return null;

  const maxFolderBytes = report.top_folders[0]?.bytes || 1;

  return (
    <div className="flex-1 overflow-y-auto p-4 space-y-5">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-zinc-100 flex items-center gap-2">
            <PieChart className="w-4.5 h-4.5 text-cyan-400" />
            <span>Analizador Instantáneo de Espacio</span>
          </h2>
          <p className="text-xs text-zinc-400 mt-0.5">
            Calculado directo en RAM en{" "}
            <span className="text-cyan-300 font-mono">
              {(report.elapsed_us / 1000).toFixed(2)} ms
            </span>{" "}
            · {report.total_files.toLocaleString("es-MX")} archivos ·{" "}
            {report.total_dirs.toLocaleString("es-MX")} carpetas ·{" "}
            <span className="text-zinc-200 font-medium">
              {formatBytes(report.total_bytes)}
            </span>
          </p>
        </div>

        <button
          type="button"
          onClick={load}
          disabled={loading}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/[0.06] hover:bg-white/[0.1] border border-white/[0.08] text-xs text-zinc-200 transition-colors cursor-pointer"
        >
          <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
          <span>Recalcular</span>
        </button>
      </div>

      {/* Category Distribution Bar */}
      <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-3.5 space-y-3">
        <div className="h-3 w-full rounded-full bg-white/[0.05] overflow-hidden flex">
          {report.categories.map((cat) => (
            <div
              key={cat.category}
              style={{ width: `${Math.max(cat.percent, 0.8)}%` }}
              className={`${CAT_COLORS[cat.category] ?? "bg-zinc-500"} h-full transition-all`}
              title={`${cat.category}: ${formatBytes(cat.bytes)} (${cat.percent.toFixed(1)}%)`}
            />
          ))}
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
          {report.categories.map((cat) => (
            <div
              key={cat.category}
              className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-white/[0.025] border border-white/[0.05] text-[11px]"
            >
              <span className="flex items-center gap-1.5 text-zinc-300 truncate">
                <span
                  className={`w-2 h-2 rounded-full shrink-0 ${
                    CAT_COLORS[cat.category] ?? "bg-zinc-500"
                  }`}
                />
                <span className="truncate">{cat.category}</span>
              </span>
              <span className="font-mono text-zinc-400 shrink-0">
                {formatBytes(cat.bytes)}
              </span>
            </div>
          ))}
        </div>
      </div>

      {/* Top Folders & Largest Files */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        {/* Heaviest Folders */}
        <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-3.5 space-y-2.5">
          <div className="flex items-center gap-1.5 text-xs font-semibold text-zinc-200">
            <Folder className="w-4 h-4 text-amber-400" />
            <span>Carpetas más pesadas</span>
          </div>

          <div className="space-y-2">
            {report.top_folders.slice(0, 12).map((f) => {
              const barPct = Math.max((f.bytes / maxFolderBytes) * 100, 2);
              return (
                <div
                  key={f.entry_id}
                  className="p-2 rounded-lg bg-white/[0.02] hover:bg-white/[0.05] border border-white/[0.05] space-y-1.5 transition-colors"
                >
                  <div className="flex items-center justify-between gap-2 text-xs">
                    <span className="font-medium text-zinc-100 truncate" title={f.path}>
                      {f.name}
                    </span>
                    <span className="font-mono text-cyan-300 shrink-0">
                      {formatBytes(f.bytes)}
                    </span>
                  </div>

                  <div className="h-1.5 w-full rounded-full bg-white/[0.06] overflow-hidden">
                    <div
                      style={{ width: `${barPct}%` }}
                      className="h-full rounded-full bg-gradient-to-r from-cyan-400 to-indigo-400"
                    />
                  </div>

                  <div className="flex items-center justify-between gap-2 text-[10px] text-zinc-500">
                    <span className="truncate font-mono">{f.path}</span>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <button
                        type="button"
                        onClick={() => onFilterFolder(f.path)}
                        className="flex items-center gap-1 px-1.5 py-0.5 rounded bg-white/[0.06] hover:bg-cyan-500/20 text-zinc-300 hover:text-cyan-200 cursor-pointer"
                        title="Buscar dentro de esta carpeta"
                      >
                        <Search className="w-2.5 h-2.5" />
                        <span>Explorar</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => onRevealPath(f.path)}
                        className="p-0.5 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                        title="Abrir en Explorador"
                      >
                        <FolderOpen className="w-3 h-3" />
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        </div>

        {/* Largest Individual Files */}
        <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-3.5 space-y-2.5">
          <div className="flex items-center gap-1.5 text-xs font-semibold text-zinc-200">
            <HardDrive className="w-4 h-4 text-cyan-400" />
            <span>Archivos individuales más grandes</span>
          </div>

          <div className="space-y-1.5">
            {report.top_files.slice(0, 15).map((file) => (
              <div
                key={file.entry_id}
                className="p-2 rounded-lg bg-white/[0.02] hover:bg-white/[0.05] border border-white/[0.05] flex items-center justify-between gap-2 transition-colors"
              >
                <div className="min-w-0 flex-1">
                  <p className="text-xs font-medium text-zinc-100 truncate">
                    {file.name}
                  </p>
                  <p className="text-[10px] text-zinc-500 font-mono truncate">
                    {splitParentDir(file.path)}
                  </p>
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  <span className="text-xs font-mono text-amber-300">
                    {formatBytes(file.bytes)}
                  </span>
                  <button
                    type="button"
                    onClick={() => onOpenPath(file.path)}
                    className="p-1 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                    title="Abrir archivo"
                  >
                    <ExternalLink className="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    onClick={() => onRevealPath(file.path)}
                    className="p-1 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                    title="Mostrar en carpeta"
                  >
                    <FolderOpen className="w-3 h-3" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}
