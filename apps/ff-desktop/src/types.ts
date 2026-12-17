export type SortMode = "Relevance" | "NameAsc" | "SizeDesc" | "ModifiedDesc";

export type UiMode = "launcher" | "explorer";

export interface SearchHit {
  entry_id: number;
  name: string;
  path: string;
  size: number;
  mtime_secs: number;
  is_dir: boolean;
  score: number;
  snippet?: string | null;
}

export interface SearchResponse {
  total_hits: number;
  elapsed_us: number;
  cancelled: boolean;
  hits: SearchHit[];
}

export interface IndexStatus {
  total_entries: number;
  directories: number;
  files: number;
  memory_bytes: number;
  delta_count: number;
  backend: string;
  root_path: string;
  indexing: boolean;
  is_mmap: boolean;
  is_remote_service: boolean;
  error: string | null;
}

export interface VolumeInfo {
  id: number;
  root_path: string;
  label: string;
  fs_type: string;
  is_ntfs: boolean;
}

export interface FilterPill {
  id: string;
  label: string;
  token: string;
  hint: string;
}

export interface ArchiveEntry {
  name: string;
  compressed_size: number;
  uncompressed_size: number;
  is_dir: boolean;
}

export interface FolderChild {
  name: string;
  is_dir: boolean;
  size: number;
}

export type PreviewPayload =
  | {
      kind: "text";
      language: string;
      content: string;
      total_lines: number;
      truncated: boolean;
      byte_size: number;
    }
  | {
      kind: "image";
      mime: string;
      data_uri: string;
      width: number | null;
      height: number | null;
      byte_size: number;
    }
  | {
      kind: "archive";
      format: string;
      total_entries: number;
      total_uncompressed: number;
      entries: ArchiveEntry[];
      truncated: boolean;
    }
  | {
      kind: "folder";
      direct_files: number;
      direct_dirs: number;
      immediate_bytes: number;
      truncated: boolean;
      top_children: FolderChild[];
    }
  | {
      kind: "pdf";
      version: string;
      byte_size: number;
    }
  | {
      kind: "binary";
      byte_size: number;
      hex_preview: string;
    }
  | {
      kind: "unsupported";
      reason: string;
      byte_size: number;
    };
