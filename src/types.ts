export interface TreeNodeDto {
  id: string;
  gnx: string;
  label: string;
  is_clone: boolean;
  is_dirty: boolean;
  is_marked: boolean;
  has_body: boolean;
  is_at_file: boolean;
  has_children: boolean;
  children: TreeNodeDto[];
}

export interface OpenFileDto {
  id: number;
  path: string;
  hasPath: boolean;
  changed: boolean;
  active: boolean;
}

export interface LogLineDto {
  id: number;
  kind: "log" | "info" | "error";
  text: string;
}

export interface ButtonChoiceDto {
  name: string;
  gnx: string;
  children: ButtonChoiceDto[];
}

export interface ScriptButtonDto {
  index: number;
  name: string;
  gnx: string;
  rclicks: ButtonChoiceDto[];
}

export interface CustomCommandDto {
  name: string;
  source: "document" | "personal" | "builtin" | "legacy";
  gnx: string;
}

export interface ChapterDto {
  name: string;
  pos_id: string;
}

export interface LeoCommandDto {
  name: string;
  does: string;
}

export interface WorkspaceStateDto {
  files: OpenFileDto[];
  recentFiles: string[];
  activeFileId: number | null;
  filePath: string | null;
  changed: boolean;
  tree: TreeNodeDto[];
  expanded: string[];
  selectedId: string | null;
  selectedGnx: string;
  selectedHeadline: string;
  selectedBody: string;
  selectedPath: string;
  selectedLanguage: string;
  selectedTabWidth: number;
  selectedWrap: boolean;
  selectedWrapDirective: "@wrap" | "@nowrap" | null;
  selectedIsClone: boolean;
  selectedIsMarked: boolean;
  selectedIsDirty: boolean;
  selectedIsAtFile: boolean;
  hoistDepth: number;
  hoistLabel: string | null;
  canUndo: boolean;
  canRedo: boolean;
  nodeCount: number;
  cloneCount: number;
  scriptButtons: ScriptButtonDto[];
  customCommands: CustomCommandDto[];
  chapters: ChapterDto[];
  activeChapter: string;
  logs: LogLineDto[];
  /** The open outline's `@settings`: canonical name to the value as written. */
  outlineSettings: Record<string, string>;
  personalRevision: number;
}

export interface NavEntryDto {
  key: string;
  kind: "parent" | "headline" | "body" | "generic";
  text: string;
  pos_id: string;
  gnx: string;
  line: number;
  column: number;
  len: number;
}

export interface SearchHitDto {
  pos_id: string;
  gnx: string;
  headline: string;
  in_headline: boolean;
  line: number;
  column: number;
  len: number;
  snippet: string;
}

export interface ChangedExternalDto {
  posId: string;
  headline: string;
  path: string;
}

export interface ExternalChangesDto {
  leoChanged: boolean;
  leoPath: string | null;
  externalChanged: ChangedExternalDto[];
}
