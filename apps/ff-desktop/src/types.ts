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
