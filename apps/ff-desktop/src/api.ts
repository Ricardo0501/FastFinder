import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  DuplicateReport,
  IndexStatus,
  PreviewPayload,
  SearchResponse,
  SortMode,
  StorageReport,
  UiMode,
  VolumeInfo,
} from "./types";

const isTauri = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function searchFiles(
  query: string,
  offset: number,
  limit: number,
  sort: SortMode,
  generation: number
): Promise<SearchResponse> {
  if (!isTauri()) {
    return mockSearch(query, offset, limit);
  }
  return invoke<SearchResponse>("search_files", {
    query,
    offset,
    limit,
    sort,
    generation,
  });
}

export async function getIndexStatus(): Promise<IndexStatus> {
  if (!isTauri()) {
    return {
      total_entries: 124_850,
      directories: 11_420,
      files: 113_430,
      memory_bytes: 7_820_000,
      delta_count: 3,
      backend: "BrowserPreviewMock",
      root_path: "C:\\Users\\Demo",
      indexing: false,
      is_mmap: true,
      is_remote_service: false,
      error: null,
    };
  }
  return invoke<IndexStatus>("get_index_status");
}

export async function rescanPath(path?: string, drive?: string): Promise<void> {
  if (!isTauri()) return;
  return invoke("rescan_path", {
    path: path ?? null,
    drive: drive ?? null,
  });
}

export async function listSystemVolumes(): Promise<VolumeInfo[]> {
  if (!isTauri()) {
    return [
      { id: 0, root_path: "C:\\", label: "Windows", fs_type: "NTFS", is_ntfs: true },
    ];
  }
  return invoke<VolumeInfo[]>("list_system_volumes");
}

export async function openItem(path: string): Promise<void> {
  if (!isTauri()) return;
  return invoke("open_item", { path });
}

export async function previewFile(path: string): Promise<PreviewPayload> {
  if (!isTauri()) {
    return {
      kind: "text",
      language: "markdown",
      content: "# FastFinder Quick Preview\nVista previa simulada en navegador.",
      total_lines: 2,
      truncated: false,
      byte_size: 64,
    };
  }
  return invoke<PreviewPayload>("preview_file", { path });
}

export async function analyzeStorage(): Promise<StorageReport> {
  if (!isTauri()) {
    return {
      total_bytes: 4_850_000_000,
      total_files: 42_100,
      total_dirs: 3_420,
      elapsed_us: 1_850,
      categories: [
        { category: "Video", bytes: 2_100_000_000, file_count: 140, percent: 43.3 },
        { category: "Código", bytes: 1_200_000_000, file_count: 25_000, percent: 24.7 },
        { category: "Imágenes", bytes: 950_000_000, file_count: 8_200, percent: 19.6 },
        { category: "Otros", bytes: 600_000_000, file_count: 8_760, percent: 12.4 },
      ],
      top_folders: [
        { entry_id: 1, name: "Proyectos", path: "C:\\Proyectos", bytes: 1_900_000_000, file_count: 18_400, percent: 39.2 },
      ],
      top_files: [
        { entry_id: 2, name: "demo_4k.mp4", path: "C:\\Videos\\demo_4k.mp4", bytes: 890_000_000 },
      ],
    };
  }
  return invoke<StorageReport>("analyze_storage");
}

export async function findDuplicates(
  minSizeBytes: number,
  maxGroups = 60
): Promise<DuplicateReport> {
  if (!isTauri()) {
    return {
      total_groups: 1,
      total_duplicate_files: 1,
      total_wasted_bytes: 12_500_000,
      candidates_hashed: 4,
      elapsed_ms: 18,
      cancelled: false,
      groups: [
        {
          hash_short: "a1b2c3d4e5f6",
          size_bytes: 12_500_000,
          wasted_bytes: 12_500_000,
          files: ["C:\\Downloads\\installer.exe", "C:\\Backups\\installer.exe"],
        },
      ],
    };
  }
  return invoke<DuplicateReport>("find_duplicates", {
    minSizeBytes,
    maxGroups,
  });
}

export async function revealItem(path: string): Promise<void> {
  if (!isTauri()) return;
  return invoke("reveal_item", { path });
}

export async function openTerminalAt(path: string): Promise<void> {
  if (!isTauri()) return;
  return invoke("open_terminal_at", { path });
}

export async function setUiMode(mode: UiMode): Promise<void> {
  if (!isTauri()) return;
  return invoke("set_ui_mode", { mode });
}

export async function hideMainWindow(): Promise<void> {
  if (!isTauri()) return;
  return invoke("hide_main_window");
}

export async function minimizeMainWindow(): Promise<void> {
  if (!isTauri()) return;
  return invoke("minimize_main_window");
}

export async function toggleMaximizeMainWindow(): Promise<void> {
  if (!isTauri()) return;
  return invoke("toggle_maximize_main_window");
}

export async function onIndexStatusEvent(
  cb: (status: IndexStatus) => void
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return () => {};
  }
  return listen<IndexStatus>("ff://index-status", (event) => {
    cb(event.payload);
  });
}

function mockSearch(query: string, offset: number, limit: number): SearchResponse {
  const sample = [
    { entry_id: 1, name: "PLAN_SUPREMO.md", path: "C:\\Proyectos\\FastFinder\\docs\\PLAN_SUPREMO.md", size: 22146, mtime_secs: 1765900000, is_dir: false, score: 920 },
    { entry_id: 2, name: "engine.rs", path: "C:\\Proyectos\\FastFinder\\crates\\ff-search\\src\\engine.rs", size: 18420, mtime_secs: 1765920000, is_dir: false, score: 850 },
    { entry_id: 3, name: "FastFinder", path: "C:\\Proyectos\\FastFinder", size: 0, mtime_secs: 1765925000, is_dir: true, score: 780 },
  ];
  const q = query.trim().toLowerCase();
  const filtered = q ? sample.filter((x) => x.name.toLowerCase().includes(q)) : sample;
  return {
    total_hits: filtered.length,
    elapsed_us: 340,
    cancelled: false,
    hits: filtered.slice(offset, offset + limit),
  };
}
