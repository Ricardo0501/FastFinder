import { useCallback, useEffect, useRef, useState } from "react";
import {
  getIndexStatus,
  hideMainWindow,
  listSystemVolumes,
  minimizeMainWindow,
  onIndexStatusEvent,
  openItem,
  openTerminalAt,
  rescanPath,
  revealItem,
  searchFiles,
  setUiMode,
  toggleMaximizeMainWindow,
} from "./api";
import { DuplicatesView } from "./components/DuplicatesView";
import { InspectorPane } from "./components/InspectorPane";
import { ResultsList } from "./components/ResultsList";
import { SearchBar } from "./components/SearchBar";
import { Sidebar } from "./components/Sidebar";
import { StatusFooter } from "./components/StatusFooter";
import { StorageView } from "./components/StorageView";
import { TitleBar } from "./components/TitleBar";
import type {
  ActiveView,
  IndexStatus,
  SearchHit,
  SortMode,
  UiMode,
  VolumeInfo,
} from "./types";
import { togglePillInQuery } from "./utils/filterPills";

const INITIAL_PAGE_SIZE = 140;

export default function App() {
  const [mode, setMode] = useState<UiMode>("launcher");
  const [activeView, setActiveView] = useState<ActiveView>("search");
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<SortMode>("Relevance");

  const [totalHits, setTotalHits] = useState(0);
  const [elapsedUs, setElapsedUs] = useState(0);
  const [isSearching, setIsSearching] = useState(false);
  const [itemsByIndex, setItemsByIndex] = useState<Record<number, SearchHit>>({});
  const [selectedIndex, setSelectedIndex] = useState(0);

  const [status, setStatus] = useState<IndexStatus | null>(null);
  const [volumes, setVolumes] = useState<VolumeInfo[]>([]);
  const [toast, setToast] = useState<string | null>(null);

  const inputRef = useRef<HTMLInputElement | null>(null);
  const generationRef = useRef(1);
  const inflightOffsetsRef = useRef<Set<number>>(new Set());
  const toastTimerRef = useRef<number | null>(null);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => setToast(null), 2200);
  }, []);

  const runSearchPage = useCallback(
    async (
      q: string,
      s: SortMode,
      offset: number,
      limit: number,
      gen: number,
      resetCache: boolean
    ) => {
      if (inflightOffsetsRef.current.has(offset) && !resetCache) {
        return;
      }
      inflightOffsetsRef.current.add(offset);
      if (resetCache) {
        setIsSearching(true);
      }
      try {
        const res = await searchFiles(q, offset, limit, s, gen);
        if (res.cancelled || gen !== generationRef.current) {
          return;
        }
        setTotalHits(res.total_hits);
        setElapsedUs(res.elapsed_us);
        setItemsByIndex((prev) => {
          const next: Record<number, SearchHit> = resetCache ? {} : { ...prev };
          res.hits.forEach((hit, i) => {
            next[offset + i] = hit;
          });
          return next;
        });
        if (resetCache) {
          setSelectedIndex(0);
        }
      } catch (err) {
        showToast(`Error: ${String(err)}`);
      } finally {
        inflightOffsetsRef.current.delete(offset);
        if (gen === generationRef.current) {
          setIsSearching(false);
        }
      }
    },
    [showToast]
  );

  // Trigger fresh search whenever query or sort changes.
  useEffect(() => {
    const nextGen = generationRef.current + 1;
    generationRef.current = nextGen;
    inflightOffsetsRef.current.clear();
    void runSearchPage(query, sort, 0, INITIAL_PAGE_SIZE, nextGen, true);
  }, [query, sort, runSearchPage]);

  // Bootstrap status, volumes, and listen for live index updates from Rust.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let lastRefreshStamp = "";

    void getIndexStatus().then((st) => {
      setStatus(st);
      lastRefreshStamp = `${st.total_entries}:${st.delta_count}:${st.indexing}`;
    });
    void listSystemVolumes().then(setVolumes);

    void onIndexStatusEvent((st) => {
      setStatus(st);
      const stamp = `${st.total_entries}:${st.delta_count}:${st.indexing}`;
      if (!st.indexing && stamp !== lastRefreshStamp) {
        lastRefreshStamp = stamp;
        const nextGen = generationRef.current + 1;
        generationRef.current = nextGen;
        inflightOffsetsRef.current.clear();
        void runSearchPage(query, sort, 0, INITIAL_PAGE_SIZE, nextGen, true);
      }
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      if (unlisten) unlisten();
    };
  }, [query, sort, runSearchPage]);

  // Also listen to window focus so Launcher auto-focuses the search bar.
  useEffect(() => {
    const onFocus = () => {
      inputRef.current?.focus();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  const handleRequestRange = useCallback(
    (start: number, count: number) => {
      const gen = generationRef.current;
      void runSearchPage(query, sort, start, count, gen, false);
    },
    [query, sort, runSearchPage]
  );

  const selectedHit = itemsByIndex[selectedIndex] ?? null;

  const handleOpen = useCallback(
    (hit: SearchHit) => {
      void openItem(hit.path).catch((e) => showToast(`No se pudo abrir: ${String(e)}`));
      if (mode === "launcher") {
        void hideMainWindow();
      }
    },
    [mode, showToast]
  );

  const handleReveal = useCallback(
    (hit: SearchHit) => {
      void revealItem(hit.path).catch((e) => showToast(`Error al abrir carpeta: ${String(e)}`));
    },
    [showToast]
  );

  const handleOpenTerminal = useCallback(
    (hit: SearchHit) => {
      void openTerminalAt(hit.path).catch((e) => showToast(`Error terminal: ${String(e)}`));
    },
    [showToast]
  );

  const handleCopyPath = useCallback(
    (hit: SearchHit) => {
      void navigator.clipboard.writeText(hit.path);
      showToast("Ruta copiada al portapapeles");
    },
    [showToast]
  );

  const handleCopyName = useCallback(
    (hit: SearchHit) => {
      void navigator.clipboard.writeText(hit.name);
      showToast("Nombre copiado");
    },
    [showToast]
  );

  const handleToggleMode = useCallback(() => {
    setMode((prev) => {
      const next: UiMode = prev === "launcher" ? "explorer" : "launcher";
      if (next === "launcher") {
        setActiveView("search");
      }
      void setUiMode(next);
      return next;
    });
    window.setTimeout(() => inputRef.current?.focus(), 40);
  }, []);

  const handleRescan = useCallback(
    (path?: string, drive?: string) => {
      showToast(path ? `Escaneando ${path}...` : "Re-escaneando...");
      void rescanPath(path, drive).catch((e) => showToast(`Error escaneo: ${String(e)}`));
    },
    [showToast]
  );

  // Global keyboard navigation inside the app window.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex((prev) => Math.min(Math.max(totalHits - 1, 0), prev + 1));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex((prev) => Math.max(0, prev - 1));
      } else if (e.key === "PageDown") {
        e.preventDefault();
        setSelectedIndex((prev) => Math.min(Math.max(totalHits - 1, 0), prev + 10));
      } else if (e.key === "PageUp") {
        e.preventDefault();
        setSelectedIndex((prev) => Math.max(0, prev - 10));
      } else if (e.key === "Tab") {
        e.preventDefault();
        handleToggleMode();
      } else if (e.altKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        if (mode === "launcher") {
          setMode("explorer");
          void setUiMode("explorer");
          setInspectorOpen(true);
        } else {
          setInspectorOpen((v) => !v);
        }
      } else if (e.key === "Enter" && selectedHit) {
        // Ignore Enter when user is typing inside custom path input in Sidebar.
        const activeTag = document.activeElement?.tagName;
        if (activeTag === "INPUT" && document.activeElement !== inputRef.current) {
          return;
        }
        e.preventDefault();
        if (e.ctrlKey || e.shiftKey) {
          handleReveal(selectedHit);
        } else {
          handleOpen(selectedHit);
        }
      } else if (e.ctrlKey && e.key.toLowerCase() === "c" && selectedHit) {
        const inputEl = inputRef.current;
        const hasInputSelection =
          document.activeElement === inputEl &&
          inputEl !== null &&
          inputEl.selectionStart !== inputEl.selectionEnd;
        const windowSelection = window.getSelection()?.toString() ?? "";
        if (!hasInputSelection && windowSelection.length === 0) {
          e.preventDefault();
          if (e.shiftKey) {
            handleCopyName(selectedHit);
          } else {
            handleCopyPath(selectedHit);
          }
        }
      } else if (e.key === "Escape") {
        e.preventDefault();
        if (query.length > 0) {
          setQuery("");
          inputRef.current?.focus();
        } else {
          void hideMainWindow();
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    totalHits,
    selectedHit,
    mode,
    query,
    handleToggleMode,
    handleOpen,
    handleReveal,
    handleCopyPath,
    handleCopyName,
  ]);

  return (
    <div className="h-screen w-screen p-0 overflow-hidden">
      <div className="ff-shell h-full w-full rounded-2xl border border-white/[0.12] shadow-[0_24px_80px_rgba(0,0,0,0.65)] flex flex-col overflow-hidden">
        <TitleBar
          mode={mode}
          status={status}
          inspectorOpen={inspectorOpen}
          onToggleMode={handleToggleMode}
          onToggleInspector={() => setInspectorOpen((v) => !v)}
          onMinimize={() => void minimizeMainWindow()}
          onToggleMaximize={() => void toggleMaximizeMainWindow()}
          onHide={() => void hideMainWindow()}
        />

        <SearchBar
          inputRef={inputRef}
          query={query}
          sort={sort}
          totalHits={totalHits}
          elapsedUs={elapsedUs}
          isSearching={isSearching}
          onQueryChange={(next) => {
            setQuery(next);
            if (activeView !== "search") setActiveView("search");
          }}
          onSortChange={setSort}
          onTogglePill={(token) => {
            if (activeView !== "search") setActiveView("search");
            setQuery((prev) => togglePillInQuery(prev, token));
            inputRef.current?.focus();
          }}
        />

        <main className="flex-1 flex min-h-0 overflow-hidden">
          {mode === "explorer" && (
            <Sidebar
              activeView={activeView}
              status={status}
              volumes={volumes}
              onChangeView={setActiveView}
              onApplyFilterQuery={(q) => {
                setActiveView("search");
                setQuery(q);
                inputRef.current?.focus();
              }}
              onRescan={handleRescan}
            />
          )}

          {mode === "explorer" && activeView === "storage" ? (
            <StorageView
              onFilterFolder={(folderPath) => {
                const leaf = folderPath.split(/[\\/]/).filter(Boolean).pop() ?? folderPath;
                setActiveView("search");
                setQuery(`path:"${leaf}" `);
                inputRef.current?.focus();
              }}
              onOpenPath={(path) => {
                void openItem(path).catch((e) => showToast(`No se pudo abrir: ${String(e)}`));
              }}
              onRevealPath={(path) => {
                void revealItem(path).catch((e) =>
                  showToast(`Error al abrir carpeta: ${String(e)}`)
                );
              }}
            />
          ) : mode === "explorer" && activeView === "duplicates" ? (
            <DuplicatesView
              onOpenPath={(path) => {
                void openItem(path).catch((e) => showToast(`No se pudo abrir: ${String(e)}`));
              }}
              onRevealPath={(path) => {
                void revealItem(path).catch((e) =>
                  showToast(`Error al abrir carpeta: ${String(e)}`)
                );
              }}
              onCopyPath={(path) => {
                void navigator.clipboard.writeText(path);
                showToast("Ruta copiada al portapapeles");
              }}
            />
          ) : (
            <>
              <ResultsList
                query={query}
                totalHits={totalHits}
                itemsByIndex={itemsByIndex}
                selectedIndex={selectedIndex}
                compact={mode === "launcher"}
                onSelectIndex={setSelectedIndex}
                onRequestRange={handleRequestRange}
                onOpen={handleOpen}
                onReveal={handleReveal}
                onCopyPath={handleCopyPath}
                onCopyName={handleCopyName}
                onOpenTerminal={handleOpenTerminal}
              />

              {mode === "explorer" && inspectorOpen && (
                <InspectorPane
                  hit={selectedHit}
                  onOpen={handleOpen}
                  onReveal={handleReveal}
                  onCopyPath={handleCopyPath}
                  onOpenTerminal={handleOpenTerminal}
                />
              )}
            </>
          )}
        </main>

        <StatusFooter toast={toast} />
      </div>
    </div>
  );
}
