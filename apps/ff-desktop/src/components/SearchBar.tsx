import type { RefObject } from "react";
import { ArrowUpDown, Search, X } from "lucide-react";
import type { SortMode } from "../types";
import { FILTER_PILLS, isPillActive } from "../utils/filterPills";

interface SearchBarProps {
  inputRef: RefObject<HTMLInputElement | null>;
  query: string;
  sort: SortMode;
  totalHits: number;
  elapsedUs: number;
  isSearching: boolean;
  onQueryChange: (next: string) => void;
  onSortChange: (next: SortMode) => void;
  onTogglePill: (token: string) => void;
}

export function SearchBar({
  inputRef,
  query,
  sort,
  totalHits,
  elapsedUs,
  isSearching,
  onQueryChange,
  onSortChange,
  onTogglePill,
}: SearchBarProps) {
  const elapsedMs = (elapsedUs / 1000).toFixed(2);

  return (
    <div className="px-3.5 pt-3 pb-2.5 border-b border-white/[0.07] space-y-2.5 shrink-0">
      <div className="relative flex items-center gap-2.5 rounded-xl bg-white/[0.05] border border-white/[0.1] focus-within:border-cyan-400/60 focus-within:bg-white/[0.07] focus-within:shadow-[0_0_0_3px_rgba(34,211,238,0.12)] px-3.5 py-2.5 transition-all">
        <Search
          className={`w-4.5 h-4.5 shrink-0 transition-colors ${
            isSearching ? "text-cyan-300 animate-pulse" : "text-cyan-400"
          }`}
        />

        <input
          ref={inputRef}
          type="text"
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          placeholder='Busca archivos o contenido... (ej. ext:rs content:"fn main", size:>50mb, ~config)'
          spellCheck={false}
          autoFocus
          className="w-full bg-transparent text-[15px] text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
        />

        {query.length > 0 && (
          <button
            type="button"
            onClick={() => onQueryChange("")}
            className="p-1 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.1] transition-colors cursor-pointer"
            title="Limpiar búsqueda"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}

        <div className="hidden sm:flex items-center gap-2 pl-2 border-l border-white/[0.08] shrink-0">
          <span className="text-[11px] font-mono text-zinc-400 whitespace-nowrap">
            {totalHits.toLocaleString("es-MX")} ·{" "}
            <span className="text-cyan-300">{elapsedMs} ms</span>
          </span>

          <div className="flex items-center gap-1 bg-white/[0.04] border border-white/[0.07] rounded-lg px-1.5 py-1">
            <ArrowUpDown className="w-3 h-3 text-zinc-400" />
            <select
              value={sort}
              onChange={(e) => onSortChange(e.target.value as SortMode)}
              className="bg-transparent text-[11px] text-zinc-200 focus:outline-none cursor-pointer"
              title="Ordenar resultados"
            >
              <option value="Relevance" className="bg-zinc-900">
                Relevancia
              </option>
              <option value="NameAsc" className="bg-zinc-900">
                Nombre
              </option>
              <option value="SizeDesc" className="bg-zinc-900">
                Mayor tamaño
              </option>
              <option value="ModifiedDesc" className="bg-zinc-900">
                Más recientes
              </option>
            </select>
          </div>
        </div>
      </div>

      {/* Bidirectional Visual Filter Pills */}
      <div className="flex items-center gap-1.5 overflow-x-auto pb-0.5">
        {FILTER_PILLS.map((pill) => {
          const active = isPillActive(query, pill.token);
          return (
            <button
              key={pill.id}
              type="button"
              onClick={() => onTogglePill(pill.token)}
              title={`${pill.hint} (${pill.token})`}
              className={`px-2.5 py-1 rounded-full text-[11px] font-medium whitespace-nowrap border transition-all cursor-pointer ${
                active
                  ? "bg-cyan-500/20 text-cyan-200 border-cyan-400/50 shadow-[0_0_10px_rgba(34,211,238,0.18)]"
                  : "bg-white/[0.03] text-zinc-400 border-white/[0.07] hover:text-zinc-200 hover:bg-white/[0.07]"
              }`}
            >
              {pill.label}
            </button>
          );
        })}
      </div>
    </div>
  );
}
