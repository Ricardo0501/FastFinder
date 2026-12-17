interface StatusFooterProps {
  toast: string | null;
}

export function StatusFooter({ toast }: StatusFooterProps) {
  return (
    <footer className="h-8 px-3.5 border-t border-white/[0.07] bg-white/[0.02] flex items-center justify-between text-[11px] text-zinc-500 shrink-0">
      <div className="flex items-center gap-3 overflow-x-auto whitespace-nowrap">
        <span>
          <kbd className="px-1 py-0.5 rounded bg-white/[0.07] text-zinc-300 font-mono text-[10px]">
            ↵
          </kbd>{" "}
          Abrir
        </span>
        <span>
          <kbd className="px-1 py-0.5 rounded bg-white/[0.07] text-zinc-300 font-mono text-[10px]">
            Ctrl+↵
          </kbd>{" "}
          Carpeta
        </span>
        <span>
          <kbd className="px-1 py-0.5 rounded bg-white/[0.07] text-zinc-300 font-mono text-[10px]">
            Ctrl+C
          </kbd>{" "}
          Copiar ruta
        </span>
        <span>
          <kbd className="px-1 py-0.5 rounded bg-white/[0.07] text-zinc-300 font-mono text-[10px]">
            Tab
          </kbd>{" "}
          Launcher / Explorer
        </span>
        <span className="hidden sm:inline">
          <kbd className="px-1 py-0.5 rounded bg-white/[0.07] text-zinc-300 font-mono text-[10px]">
            Alt+Space
          </kbd>{" "}
          Invocar
        </span>
      </div>

      {toast && (
        <span className="px-2 py-0.5 rounded-full bg-cyan-500/20 border border-cyan-400/40 text-cyan-200 text-[10px] font-medium shrink-0">
          {toast}
        </span>
      )}
    </footer>
  );
}
