import { useEffect, useState } from "react";
import {
  Copy,
  CopyCheck,
  ExternalLink,
  FolderOpen,
  Layers,
  Loader2,
  ShieldCheck,
} from "lucide-react";
import { findDuplicates } from "../api";
import type { DuplicateReport } from "../types";
import { formatBytes } from "../utils/format";

interface DuplicatesViewProps {
  onOpenPath: (path: string) => void;
  onRevealPath: (path: string) => void;
  onCopyPath: (path: string) => void;
}

const SIZE_PRESETS = [
  { label: ">= 10 KB", bytes: 10 * 1024 },
  { label: ">= 100 KB", bytes: 100 * 1024 },
  { label: ">= 1 MB", bytes: 1024 * 1024 },
  { label: ">= 10 MB", bytes: 10 * 1024 * 1024 },
];

export function DuplicatesView({
  onOpenPath,
  onRevealPath,
  onCopyPath,
}: DuplicatesViewProps) {
  const [minBytes, setMinBytes] = useState(100 * 1024);
  const [report, setReport] = useState<DuplicateReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const runScan = (threshold: number) => {
    setLoading(true);
    setError(null);
    void findDuplicates(threshold, 60)
      .then(setReport)
      .catch((e) => setError(String(e)))
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    runScan(minBytes);
  }, [minBytes]);

  return (
    <div className="flex-1 overflow-y-auto p-4 space-y-4">
      {/* Header & Threshold Controls */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-zinc-100 flex items-center gap-2">
            <Layers className="w-4.5 h-4.5 text-cyan-400" />
            <span>Cazador de Duplicados BLAKE3</span>
          </h2>
          <p className="text-xs text-zinc-400 mt-0.5">
            Verificación criptográfica en 3 etapas (Tamaño → Parcial 4 KB → Hash completo).
          </p>
        </div>

        <div className="flex items-center gap-1.5 flex-wrap">
          {SIZE_PRESETS.map((p) => (
            <button
              key={p.label}
              type="button"
              onClick={() => setMinBytes(p.bytes)}
              className={`px-2.5 py-1 rounded-full text-[11px] font-medium border transition-colors cursor-pointer ${
                minBytes === p.bytes
                  ? "bg-cyan-500/20 text-cyan-200 border-cyan-400/50"
                  : "bg-white/[0.04] text-zinc-400 border-white/[0.08] hover:text-white"
              }`}
            >
              {p.label}
            </button>
          ))}
        </div>
      </div>

      {/* Summary Banner */}
      {loading ? (
        <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-6 flex items-center justify-center gap-2.5 text-sm text-zinc-300">
          <Loader2 className="w-5 h-5 animate-spin text-cyan-400" />
          <span>Calculando hashes paralelos BLAKE3...</span>
        </div>
      ) : error ? (
        <div className="rounded-xl bg-rose-500/10 border border-rose-500/30 p-4 text-xs text-rose-200">
          {error}
        </div>
      ) : report ? (
        <>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
            <div className="rounded-xl bg-gradient-to-br from-amber-500/15 to-orange-500/10 border border-amber-400/30 p-3">
              <p className="text-[10px] uppercase tracking-wider text-amber-300">
                Espacio recuperable
              </p>
              <p className="text-lg font-bold font-mono text-amber-100 mt-0.5">
                {formatBytes(report.total_wasted_bytes)}
              </p>
            </div>
            <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-3">
              <p className="text-[10px] uppercase tracking-wider text-zinc-400">
                Grupos idénticos
              </p>
              <p className="text-lg font-bold font-mono text-zinc-100 mt-0.5">
                {report.total_groups}
              </p>
            </div>
            <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-3">
              <p className="text-[10px] uppercase tracking-wider text-zinc-400">
                Copias extra
              </p>
              <p className="text-lg font-bold font-mono text-zinc-100 mt-0.5">
                {report.total_duplicate_files}
              </p>
            </div>
            <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-3">
              <p className="text-[10px] uppercase tracking-wider text-zinc-400">
                Tiempo ({report.candidates_hashed} hashes)
              </p>
              <p className="text-lg font-bold font-mono text-cyan-300 mt-0.5">
                {report.elapsed_ms} ms
              </p>
            </div>
          </div>

          {report.groups.length === 0 ? (
            <div className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-8 flex flex-col items-center text-center gap-2 text-zinc-400">
              <CopyCheck className="w-8 h-8 text-emerald-400" />
              <p className="text-sm font-medium text-zinc-200">
                Sin duplicados para el umbral seleccionado
              </p>
              <p className="text-xs text-zinc-500">
                Prueba bajar el tamaño mínimo a 10 KB si deseas una revisión más profunda.
              </p>
            </div>
          ) : (
            <div className="space-y-2.5">
              {report.groups.map((group) => (
                <div
                  key={group.hash_short}
                  className="rounded-xl bg-white/[0.03] border border-white/[0.07] p-3 space-y-2"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 pb-1.5 border-b border-white/[0.06]">
                    <div className="flex items-center gap-2 text-xs">
                      <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" />
                      <span className="font-mono text-[11px] px-1.5 py-0.5 rounded bg-white/[0.06] text-cyan-300">
                        BLAKE3:{group.hash_short}
                      </span>
                      <span className="text-zinc-300 font-medium">
                        {group.files.length} copias · {formatBytes(group.size_bytes)} c/u
                      </span>
                    </div>
                    <span className="text-[11px] font-mono text-amber-300">
                      Desperdicio: {formatBytes(group.wasted_bytes)}
                    </span>
                  </div>

                  <div className="space-y-1">
                    {group.files.map((filePath) => (
                      <div
                        key={filePath}
                        className="flex items-center justify-between gap-2 px-2 py-1 rounded-lg hover:bg-white/[0.04] text-[11px]"
                      >
                        <span className="font-mono text-zinc-300 truncate" title={filePath}>
                          {filePath}
                        </span>
                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            type="button"
                            onClick={() => onOpenPath(filePath)}
                            className="p-1 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                            title="Abrir archivo"
                          >
                            <ExternalLink className="w-3 h-3" />
                          </button>
                          <button
                            type="button"
                            onClick={() => onRevealPath(filePath)}
                            className="p-1 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                            title="Mostrar en Explorador"
                          >
                            <FolderOpen className="w-3 h-3 text-amber-400" />
                          </button>
                          <button
                            type="button"
                            onClick={() => onCopyPath(filePath)}
                            className="p-1 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                            title="Copiar ruta"
                          >
                            <Copy className="w-3 h-3" />
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          )}
        </>
      ) : null}
    </div>
  );
}
