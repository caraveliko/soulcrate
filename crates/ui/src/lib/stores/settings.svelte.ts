import { fetchBackendSettings, saveBackendSettings } from "../api/settings";

// ============================================================
// SoulCrate — Store reactivo de Opciones y Apariencia (Fase 1+2)
// Inspirado en el análisis de Mp3tag v3.37.1 y diseño de temas.
// ============================================================

export type ColorMode = "dark" | "light" | "system";
export type ThemePresetId =
  | "sala"
  | "obsidiana"
  | "papel"
  | "pizarra"
  | "bosque"
  | "contraste"
  | "personalizado";
export type RadiusStyle = "sharp" | "soft" | "rounded";
export type Density = "compact" | "comfortable" | "spacious";
export type CoverGridSize = "sm" | "md" | "lg" | "xl";
export type PlayerBarStyle = "full" | "compact" | "minimal";
export type LibraryViewModePref = "albums" | "grouped" | "artists" | "tracks" | "genres";
export type ColumnAlign = "left" | "center" | "right";
export type FieldType = "text" | "multiline" | "select";
export type FindStrategy =
  | "contains"
  | "begins_with"
  | "ends_with"
  | "matches_content"
  | "matches_word"
  | "regex";

export interface ColumnDef {
  id: string;
  label: string;
  expr: string;
  visible: boolean;
  width: number;
  align: ColumnAlign;
  numeric?: boolean;
}

export interface TagPanelFieldDef {
  key: string;
  label: string;
  type: FieldType;
  visible: boolean;
  rows: number;
  defaultValue: string;
  customValues: string[];
}

export interface FieldMappingDef {
  id: string;
  source: string;
  target: string;
}

export interface ThemePreset {
  id: Exclude<ThemePresetId, "personalizado">;
  name: string;
  description: string;
  mode: "dark" | "light";
  bgApp: string;
  bgSurface: string;
  bgElevated: string;
  bgHover: string;
  bgInset: string;
  accent: string;
  accentHover: string;
  accentContrast: string;
  textPrimary: string;
  textSecondary: string;
  textMuted: string;
  sidebarBg: string;
}

export interface SoulcrateSettings {
  version: number;

  appearance: {
    preset: ThemePresetId;
    colorMode: ColorMode;
    accent: string;
    bgApp: string;
    bgSurface: string;
    bgElevated: string;
    ambientGlow: boolean;
    radiusStyle: RadiusStyle;
    shadows: boolean;
    density: Density;
  };

  typography: {
    fontSans: string;
    fontDisplay: string;
    fontMono: string;
    baseFontSize: number; // 12 - 18
    uiScale: number; // 85 - 125
    iconScale: number; // 85 - 130
  };

  layout: {
    sidebarWidth: number; // 180 - 300
    showPlaylistsSection: boolean;
    showToolsSection: boolean;
    showReviewsNav: boolean;
    showSoulseekNav: boolean;
    showConverterNav: boolean;
    showHealthNav: boolean;
    inspectorDefaultOpen: boolean;
    playerBarStyle: PlayerBarStyle;
    defaultLibraryView: LibraryViewModePref;
    coverGridSize: CoverGridSize;
    showNowPlayingArtInSidebar: boolean;
    titleShowsSection: boolean;
  };

  tables: {
    gridLines: boolean;
    zebraRows: boolean;
    naturalSort: boolean;
    jumpOnEdit: boolean;
    columns: ColumnDef[];
  };

  tagPanel: {
    showCover: boolean;
    showFolderBar: boolean;
    autosaveOnSwitch: boolean;
    autocomplete: boolean;
    preferExistingValues: boolean;
    fields: TagPanelFieldDef[];
  };

  tagsAndFiles: {
    leadingZerosTrack: boolean;
    leadingZerosDisc: boolean;
    preserveFileTime: boolean;
    folderSeparatorReplacement: string;
    defaultCoverFilename: string;
    hideFirstFolderImageAsCover: boolean;
    fileFilterExtensions: string;
    hideStandardGenres: boolean;
    customGenres: string[];
    fieldMappings: FieldMappingDef[];
    id3WriteV2: boolean;
    id3WriteV1: boolean;
    id3Language: string;
    mp4ReuseUnmodifiedAtoms: boolean;
  };

  behavior: {
    defaultFindStrategy: FindStrategy;
    findCaseSensitive: boolean;
    keepMovedFilesInList: boolean;
    confirmOnSave: boolean;
    confirmOnDeleteFile: boolean;
    confirmOnRemoveTags: boolean;
    confirmOnActionWarning: boolean;
    confirmOnImportCover: boolean;
    confirmOnUnsavedChanges: boolean;
    notifyOnExport: boolean;
    autoApplyFilter: boolean;
  };

  library: {
    favoriteDirectory: string;
    coverDirectory: string;
    startupDirectoryMode: "empty" | "previous" | "favorite";
    defaultReplayGain: "off" | "track" | "album";
    playlistExtendedM3u: boolean;
    playlistRelativePaths: boolean;
    playlistWriteUtf8Bom: boolean;
    playlistConfirmDialog: boolean;
  };

  network: {
    discogsCoverSize: "small" | "medium" | "large";
    musicbrainzCoverSize: "250" | "500" | "1200" | "original";
    requestTimeoutSec: number;
    useProxy: boolean;
    proxyHost: string;
    proxyPort: number;
  };

  shortcuts: Record<string, string>;
}

export interface SettingsProfile {
  id: string;
  name: string;
  createdAt: string;
  settings: SoulcrateSettings;
}

export const STORAGE_KEY = "sc.settings.v1";
export const PROFILES_KEY = "sc.settings.profiles.v1";

export const THEME_PRESETS: ThemePreset[] = [
  {
    id: "sala",
    name: "Sala de escucha",
    description: "Tinta, papel envejecido y latón cálido",
    mode: "dark",
    bgApp: "#14110d",
    bgSurface: "#1b1712",
    bgElevated: "#24201a",
    bgHover: "#2d2820",
    bgInset: "#100e0b",
    accent: "#c9a06a",
    accentHover: "#dfb886",
    accentContrast: "#1c1409",
    textPrimary: "#f1e9dc",
    textSecondary: "#b5a894",
    textMuted: "#857a6a",
    sidebarBg: "linear-gradient(180deg, #171310 0%, #110e0c 100%)",
  },
  {
    id: "obsidiana",
    name: "Obsidiana",
    description: "Negro profundo de estudio con ámbar sutil",
    mode: "dark",
    bgApp: "#0b0b0c",
    bgSurface: "#121215",
    bgElevated: "#1a1a1f",
    bgHover: "#23232a",
    bgInset: "#070708",
    accent: "#e2a856",
    accentHover: "#f0be74",
    accentContrast: "#181006",
    textPrimary: "#f3f3f5",
    textSecondary: "#a7a7b3",
    textMuted: "#71717f",
    sidebarBg: "linear-gradient(180deg, #0f0f12 0%, #09090b 100%)",
  },
  {
    id: "pizarra",
    name: "Pizarra fría",
    description: "Grafito azulado y acento cobalto suave",
    mode: "dark",
    bgApp: "#0f141a",
    bgSurface: "#151c24",
    bgElevated: "#1d2631",
    bgHover: "#263240",
    bgInset: "#0b0f14",
    accent: "#6ea8d9",
    accentHover: "#8ec0eb",
    accentContrast: "#0a1622",
    textPrimary: "#e9eff6",
    textSecondary: "#9db0c4",
    textMuted: "#6c8094",
    sidebarBg: "linear-gradient(180deg, #131921 0%, #0d1218 100%)",
  },
  {
    id: "bosque",
    name: "Musgo nocturno",
    description: "Verde pino oscuro y salvia envejecida",
    mode: "dark",
    bgApp: "#0f1411",
    bgSurface: "#151c18",
    bgElevated: "#1d2620",
    bgHover: "#26322a",
    bgInset: "#0b0f0c",
    accent: "#8ab895",
    accentHover: "#a4cca9",
    accentContrast: "#0d1a10",
    textPrimary: "#e8f0ea",
    textSecondary: "#9db2a3",
    textMuted: "#6d8274",
    sidebarBg: "linear-gradient(180deg, #131915 0%, #0c110e 100%)",
  },
  {
    id: "papel",
    name: "Papel editorial",
    description: "Claro cálido, ideal para catalogar de día",
    mode: "light",
    bgApp: "#f4efe6",
    bgSurface: "#faf7f1",
    bgElevated: "#ffffff",
    bgHover: "#ebe3d5",
    bgInset: "#e9e2d5",
    accent: "#9e6b2d",
    accentHover: "#835720",
    accentContrast: "#fdfaf5",
    textPrimary: "#231c13",
    textSecondary: "#5e5344",
    textMuted: "#877b6a",
    sidebarBg: "linear-gradient(180deg, #eee7db 0%, #e6ded0 100%)",
  },
  {
    id: "contraste",
    name: "Alto contraste",
    description: "Máxima legibilidad en tablas y metadatos",
    mode: "dark",
    bgApp: "#000000",
    bgSurface: "#0c0c0c",
    bgElevated: "#171717",
    bgHover: "#242424",
    bgInset: "#050505",
    accent: "#ffd166",
    accentHover: "#ffe094",
    accentContrast: "#0a0800",
    textPrimary: "#ffffff",
    textSecondary: "#d4d4d4",
    textMuted: "#a3a3a3",
    sidebarBg: "linear-gradient(180deg, #090909 0%, #000000 100%)",
  },
];

export const DEFAULT_COLUMNS: ColumnDef[] = [
  { id: "track", label: "Pista", expr: "%track%", visible: true, width: 64, align: "right", numeric: true },
  { id: "title", label: "Título", expr: "%title%", visible: true, width: 240, align: "left" },
  { id: "artist", label: "Artista", expr: "%artist%", visible: true, width: 180, align: "left" },
  { id: "album", label: "Álbum", expr: "%album%", visible: true, width: 190, align: "left" },
  { id: "albumartist", label: "Artista del álbum", expr: "%albumartist%", visible: false, width: 180, align: "left" },
  { id: "year", label: "Año", expr: "%year%", visible: true, width: 72, align: "center", numeric: true },
  { id: "genre", label: "Género", expr: "%genre%", visible: true, width: 140, align: "left" },
  { id: "duration", label: "Duración", expr: "%_length%", visible: true, width: 82, align: "right", numeric: true },
  { id: "codec", label: "Códec", expr: "%_codec%", visible: false, width: 86, align: "center" },
  { id: "bitrate", label: "Bitrate", expr: "%_bitrate%", visible: false, width: 86, align: "right", numeric: true },
  { id: "label", label: "Sello", expr: "%label%", visible: false, width: 150, align: "left" },
  { id: "filename", label: "Archivo", expr: "%_filename_ext%", visible: false, width: 260, align: "left" },
  { id: "path", label: "Ruta", expr: "%_folderpath%", visible: false, width: 280, align: "left" },
];

export const DEFAULT_TAG_PANEL_FIELDS: TagPanelFieldDef[] = [
  { key: "TITLE", label: "Título", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "ARTIST", label: "Artista", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "ALBUMARTIST", label: "Artista del álbum", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "ALBUM", label: "Álbum", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "DATE", label: "Año", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "TRACKNUMBER", label: "Pista", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "DISCNUMBER", label: "Disco", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "GENRE", label: "Género", type: "select", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "STYLE", label: "Estilo", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "LABEL", label: "Sello", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "CATALOGNUMBER", label: "Catálogo #", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
  { key: "COUNTRY", label: "País", type: "text", visible: false, rows: 1, defaultValue: "", customValues: [] },
  { key: "COMMENT", label: "Comentario", type: "multiline", visible: false, rows: 3, defaultValue: "", customValues: [] },
  { key: "DISCOGS_RELEASE_ID", label: "Discogs ID", type: "text", visible: true, rows: 1, defaultValue: "", customValues: [] },
];

export const DEFAULT_SHORTCUTS: Record<string, string> = {
  openOptions: "Ctrl+O",
  searchLibrary: "Ctrl+F",
  togglePlay: "Space",
  toggleInspector: "Ctrl+I",
  saveTags: "Ctrl+S",
  toggleTagPanel: "Ctrl+Q",
  toggleFilter: "F3",
  convertTagToFilename: "Alt+1",
  convertFilenameToTag: "Alt+2",
  convertFilenameToFilename: "Alt+3",
  convertTextToTag: "Alt+4",
  convertTagToTag: "Alt+5",
  openActions: "Alt+6",
  autonumberWizard: "Ctrl+K",
  refreshView: "F5",
};

export const SHORTCUT_LABELS: Record<string, string> = {
  openOptions: "Abrir Opciones y Apariencia",
  searchLibrary: "Buscar en biblioteca",
  togglePlay: "Reproducir / Pausar",
  toggleInspector: "Mostrar / Ocultar Inspector",
  saveTags: "Guardar etiquetas",
  toggleTagPanel: "Mostrar / Ocultar panel de etiquetas",
  toggleFilter: "Mostrar / Ocultar filtro",
  convertTagToFilename: "Convertir: Etiqueta → Archivo",
  convertFilenameToTag: "Convertir: Archivo → Etiqueta",
  convertFilenameToFilename: "Convertir: Archivo → Archivo",
  convertTextToTag: "Convertir: Texto → Etiqueta",
  convertTagToTag: "Convertir: Etiqueta → Etiqueta",
  openActions: "Abrir grupos de acciones",
  autonumberWizard: "Asistente de autonumeración",
  refreshView: "Actualizar vista",
};

export function createDefaultSettings(): SoulcrateSettings {
  return {
    version: 1,
    appearance: {
      preset: "sala",
      colorMode: "dark",
      accent: "#c9a06a",
      bgApp: "#14110d",
      bgSurface: "#1b1712",
      bgElevated: "#24201a",
      ambientGlow: true,
      radiusStyle: "soft",
      shadows: true,
      density: "comfortable",
    },
    typography: {
      fontSans:
        'Inter, "Avenir Next", "Segoe UI", system-ui, -apple-system, BlinkMacSystemFont, sans-serif',
      fontDisplay:
        '"Iowan Old Style", "Palatino Linotype", Palatino, "Book Antiqua", Georgia, serif',
      fontMono: 'ui-monospace, "SF Mono", SFMono-Regular, Menlo, Monaco, Consolas, monospace',
      baseFontSize: 15,
      uiScale: 100,
      iconScale: 100,
    },
    layout: {
      sidebarWidth: 216,
      showPlaylistsSection: true,
      showToolsSection: true,
      showReviewsNav: true,
      showSoulseekNav: true,
      showConverterNav: true,
      showHealthNav: true,
      inspectorDefaultOpen: false,
      playerBarStyle: "full",
      defaultLibraryView: "albums",
      coverGridSize: "md",
      showNowPlayingArtInSidebar: true,
      titleShowsSection: true,
    },
    tables: {
      gridLines: true,
      zebraRows: false,
      naturalSort: true,
      jumpOnEdit: true,
      columns: DEFAULT_COLUMNS.map((c) => ({ ...c })),
    },
    tagPanel: {
      showCover: true,
      showFolderBar: true,
      autosaveOnSwitch: false,
      autocomplete: true,
      preferExistingValues: true,
      fields: DEFAULT_TAG_PANEL_FIELDS.map((f) => ({ ...f, customValues: [...f.customValues] })),
    },
    tagsAndFiles: {
      leadingZerosTrack: true,
      leadingZerosDisc: false,
      preserveFileTime: true,
      folderSeparatorReplacement: "-",
      defaultCoverFilename: "cover.jpg",
      hideFirstFolderImageAsCover: false,
      fileFilterExtensions: "*.mp3;*.flac;*.m4a;*.ogg;*.opus;*.wav;*.aiff",
      hideStandardGenres: false,
      customGenres: [],
      fieldMappings: [],
      id3WriteV2: true,
      id3WriteV1: false,
      id3Language: "spa",
      mp4ReuseUnmodifiedAtoms: true,
    },
    behavior: {
      defaultFindStrategy: "contains",
      findCaseSensitive: false,
      keepMovedFilesInList: true,
      confirmOnSave: false,
      confirmOnDeleteFile: true,
      confirmOnRemoveTags: true,
      confirmOnActionWarning: true,
      confirmOnImportCover: false,
      confirmOnUnsavedChanges: true,
      notifyOnExport: true,
      autoApplyFilter: true,
    },
    library: {
      favoriteDirectory: "",
      coverDirectory: "",
      startupDirectoryMode: "previous",
      defaultReplayGain: "off",
      playlistExtendedM3u: true,
      playlistRelativePaths: true,
      playlistWriteUtf8Bom: true,
      playlistConfirmDialog: true,
    },
    network: {
      discogsCoverSize: "large",
      musicbrainzCoverSize: "1200",
      requestTimeoutSec: 15,
      useProxy: false,
      proxyHost: "",
      proxyPort: 8080,
    },
    shortcuts: { ...DEFAULT_SHORTCUTS },
  };
}

function deepMergeSettings(base: SoulcrateSettings, raw: unknown): SoulcrateSettings {
  if (!raw || typeof raw !== "object") return base;
  const r = raw as Partial<SoulcrateSettings>;
  return {
    version: 1,
    appearance: { ...base.appearance, ...(r.appearance ?? {}) },
    typography: { ...base.typography, ...(r.typography ?? {}) },
    layout: { ...base.layout, ...(r.layout ?? {}) },
    tables: {
      ...base.tables,
      ...(r.tables ?? {}),
      columns: Array.isArray(r.tables?.columns) && r.tables.columns.length > 0
        ? r.tables.columns.map((c) => ({ ...c }))
        : base.tables.columns,
    },
    tagPanel: {
      ...base.tagPanel,
      ...(r.tagPanel ?? {}),
      fields: Array.isArray(r.tagPanel?.fields) && r.tagPanel.fields.length > 0
        ? r.tagPanel.fields.map((f) => ({
            ...f,
            customValues: Array.isArray(f.customValues) ? [...f.customValues] : [],
          }))
        : base.tagPanel.fields,
    },
    tagsAndFiles: {
      ...base.tagsAndFiles,
      ...(r.tagsAndFiles ?? {}),
      customGenres: Array.isArray(r.tagsAndFiles?.customGenres)
        ? [...r.tagsAndFiles.customGenres]
        : base.tagsAndFiles.customGenres,
      fieldMappings: Array.isArray(r.tagsAndFiles?.fieldMappings)
        ? r.tagsAndFiles.fieldMappings.map((m) => ({ ...m }))
        : base.tagsAndFiles.fieldMappings,
    },
    behavior: { ...base.behavior, ...(r.behavior ?? {}) },
    library: { ...base.library, ...(r.library ?? {}) },
    network: { ...base.network, ...(r.network ?? {}) },
    shortcuts: { ...base.shortcuts, ...(r.shortcuts ?? {}) },
  };
}

function loadSettings(): SoulcrateSettings {
  const base = createDefaultSettings();
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return base;
    return deepMergeSettings(base, JSON.parse(raw));
  } catch {
    return base;
  }
}

function loadProfiles(): SettingsProfile[] {
  try {
    const raw = localStorage.getItem(PROFILES_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function hexToRgb(hex: string): { r: number; g: number; b: number } | null {
  const clean = hex.replace("#", "").trim();
  if (clean.length !== 6) return null;
  const n = Number.parseInt(clean, 16);
  if (Number.isNaN(n)) return null;
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}

function shiftHex(hex: string, amount: number): string {
  const rgb = hexToRgb(hex);
  if (!rgb) return hex;
  const clamp = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
  const r = clamp(rgb.r + amount);
  const g = clamp(rgb.g + amount);
  const b = clamp(rgb.b + amount);
  return `#${[r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

function contrastFor(hex: string): string {
  const rgb = hexToRgb(hex);
  if (!rgb) return "#1c1409";
  const lum = (0.299 * rgb.r + 0.587 * rgb.g + 0.114 * rgb.b) / 255;
  return lum > 0.58 ? "#14110d" : "#f8f5ef";
}

function resolveEffectiveMode(mode: ColorMode): "dark" | "light" {
  if (mode === "light" || mode === "dark") return mode;
  if (typeof window !== "undefined" && window.matchMedia?.("(prefers-color-scheme: light)").matches) {
    return "light";
  }
  return "dark";
}

export function applySettingsToDocument(s: SoulcrateSettings): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const preset = THEME_PRESETS.find((p) => p.id === s.appearance.preset);
  const effectiveMode =
    s.appearance.preset === "personalizado"
      ? resolveEffectiveMode(s.appearance.colorMode)
      : preset?.mode ?? resolveEffectiveMode(s.appearance.colorMode);

  root.dataset.theme = effectiveMode;
  root.dataset.density = s.appearance.density;
  root.dataset.gridLines = s.tables.gridLines ? "1" : "0";
  root.dataset.zebra = s.tables.zebraRows ? "1" : "0";
  root.dataset.glow = s.appearance.ambientGlow ? "1" : "0";
  root.dataset.shadows = s.appearance.shadows ? "1" : "0";
  root.dataset.coverSize = s.layout.coverGridSize;
  root.dataset.playerBar = s.layout.playerBarStyle;

  root.style.colorScheme = effectiveMode;

  const isLight = effectiveMode === "light";
  const bgApp = s.appearance.bgApp;
  const bgSurface = s.appearance.bgSurface;
  const bgElevated = s.appearance.bgElevated;
  const accent = s.appearance.accent;
  const accentRgb = hexToRgb(accent);

  root.style.setProperty("--bg-app", bgApp);
  root.style.setProperty("--bg-surface", bgSurface);
  root.style.setProperty("--bg-elevated", bgElevated);
  root.style.setProperty("--bg-hover", preset && s.appearance.preset !== "personalizado" ? preset.bgHover : shiftHex(bgElevated, isLight ? -12 : 12));
  root.style.setProperty("--bg-inset", preset && s.appearance.preset !== "personalizado" ? preset.bgInset : shiftHex(bgApp, isLight ? -10 : -5));
  root.style.setProperty(
    "--sidebar-bg",
    preset && s.appearance.preset !== "personalizado"
      ? preset.sidebarBg
      : `linear-gradient(180deg, ${shiftHex(bgSurface, isLight ? -6 : -3)} 0%, ${shiftHex(bgApp, isLight ? -14 : -5)} 100%)`,
  );

  root.style.setProperty("--accent", accent);
  root.style.setProperty(
    "--accent-hover",
    preset && s.appearance.preset !== "personalizado" ? preset.accentHover : shiftHex(accent, isLight ? -18 : 22),
  );
  root.style.setProperty(
    "--accent-contrast",
    preset && s.appearance.preset !== "personalizado" ? preset.accentContrast : contrastFor(accent),
  );
  if (accentRgb) {
    root.style.setProperty("--accent-soft", `rgba(${accentRgb.r}, ${accentRgb.g}, ${accentRgb.b}, ${isLight ? 0.14 : 0.16})`);
    root.style.setProperty("--accent-glow", `rgba(${accentRgb.r}, ${accentRgb.g}, ${accentRgb.b}, ${isLight ? 0.08 : 0.075})`);
  }

  if (preset && s.appearance.preset !== "personalizado") {
    root.style.setProperty("--text-primary", preset.textPrimary);
    root.style.setProperty("--text-secondary", preset.textSecondary);
    root.style.setProperty("--text-muted", preset.textMuted);
  } else if (isLight) {
    root.style.setProperty("--text-primary", "#231c13");
    root.style.setProperty("--text-secondary", "#5e5344");
    root.style.setProperty("--text-muted", "#877b6a");
  } else {
    root.style.setProperty("--text-primary", "#f1e9dc");
    root.style.setProperty("--text-secondary", "#b5a894");
    root.style.setProperty("--text-muted", "#857a6a");
  }

  root.style.setProperty("--border-subtle", isLight ? "rgba(35, 28, 19, 0.10)" : "rgba(241, 229, 211, 0.08)");
  root.style.setProperty("--border-strong", isLight ? "rgba(35, 28, 19, 0.20)" : "rgba(241, 229, 211, 0.17)");

  const radii =
    s.appearance.radiusStyle === "sharp"
      ? { sm: "2px", md: "4px", lg: "6px" }
      : s.appearance.radiusStyle === "rounded"
        ? { sm: "12px", md: "18px", lg: "24px" }
        : { sm: "8px", md: "12px", lg: "18px" };
  root.style.setProperty("--radius-sm", radii.sm);
  root.style.setProperty("--radius-md", radii.md);
  root.style.setProperty("--radius-lg", radii.lg);

  if (s.appearance.shadows) {
    root.style.setProperty("--shadow-sm", isLight ? "0 1px 2px rgba(35, 28, 19, 0.08)" : "0 1px 2px rgba(0, 0, 0, 0.3)");
    root.style.setProperty("--shadow-md", isLight ? "0 10px 26px rgba(35, 28, 19, 0.10)" : "0 12px 32px rgba(0, 0, 0, 0.38)");
    root.style.setProperty("--shadow-lg", isLight ? "0 22px 54px rgba(35, 28, 19, 0.16)" : "0 28px 70px rgba(0, 0, 0, 0.55)");
  } else {
    root.style.setProperty("--shadow-sm", "none");
    root.style.setProperty("--shadow-md", "none");
    root.style.setProperty("--shadow-lg", "none");
  }

  root.style.setProperty("--font-sans", s.typography.fontSans);
  root.style.setProperty("--font-display", s.typography.fontDisplay);
  root.style.setProperty("--font-mono", s.typography.fontMono);
  root.style.setProperty("--base-font-size", `${s.typography.baseFontSize}px`);
  root.style.setProperty("--ui-scale", `${s.typography.uiScale / 100}`);
  root.style.setProperty("--icon-scale", `${s.typography.iconScale / 100}`);
  root.style.setProperty("--sidebar-width", `${s.layout.sidebarWidth}px`);

  const playerHeight =
    s.layout.playerBarStyle === "minimal" ? "58px" : s.layout.playerBarStyle === "compact" ? "66px" : "76px";
  root.style.setProperty("--player-bar-height", playerHeight);

  const densityPad =
    s.appearance.density === "compact"
      ? "0.3rem 0.55rem"
      : s.appearance.density === "spacious"
        ? "0.7rem 1rem"
        : "0.48rem 0.85rem";
  root.style.setProperty("--density-pad", densityPad);

  const coverMin =
    s.layout.coverGridSize === "sm"
      ? "138px"
      : s.layout.coverGridSize === "lg"
        ? "210px"
        : s.layout.coverGridSize === "xl"
          ? "252px"
          : "172px";
  root.style.setProperty("--cover-grid-min", coverMin);
}

class SettingsStore {
  value = $state<SoulcrateSettings>(loadSettings());
  profiles = $state<SettingsProfile[]>(loadProfiles());
  private syncTimer: ReturnType<typeof setTimeout> | null = null;

  constructor() {
    applySettingsToDocument(this.value);
  }

  async hydrateFromBackend(): Promise<void> {
    try {
      const remote = await fetchBackendSettings();
      if (!remote) return;
      this.value = deepMergeSettings(createDefaultSettings(), remote);
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(this.value));
      } catch {
        // Ignore
      }
      applySettingsToDocument(this.value);
    } catch {
      // Daemon offline or unavailable — keep localStorage settings
    }
  }

  persist() {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(this.value));
    } catch {
      // Storage unavailable or full
    }
    applySettingsToDocument(this.value);
    if (this.syncTimer) clearTimeout(this.syncTimer);
    this.syncTimer = setTimeout(() => {
      void saveBackendSettings(
        JSON.parse(JSON.stringify(this.value)) as Record<string, unknown>,
      ).catch(() => {
        // Keep local copy silently if daemon is offline
      });
    }, 350);
  }

  applyPreset(id: Exclude<ThemePresetId, "personalizado">) {
    const preset = THEME_PRESETS.find((p) => p.id === id);
    if (!preset) return;
    this.value.appearance.preset = preset.id;
    this.value.appearance.colorMode = preset.mode;
    this.value.appearance.accent = preset.accent;
    this.value.appearance.bgApp = preset.bgApp;
    this.value.appearance.bgSurface = preset.bgSurface;
    this.value.appearance.bgElevated = preset.bgElevated;
    this.persist();
  }

  markCustomAppearance() {
    this.value.appearance.preset = "personalizado";
    this.persist();
  }

  resetAll() {
    this.value = createDefaultSettings();
    this.persist();
  }

  resetColumns() {
    this.value.tables.columns = DEFAULT_COLUMNS.map((c) => ({ ...c }));
    this.persist();
  }

  resetTagFields() {
    this.value.tagPanel.fields = DEFAULT_TAG_PANEL_FIELDS.map((f) => ({
      ...f,
      customValues: [...f.customValues],
    }));
    this.persist();
  }

  resetShortcuts() {
    this.value.shortcuts = { ...DEFAULT_SHORTCUTS };
    this.persist();
  }

  saveProfile(name: string) {
    const trimmed = name.trim();
    if (!trimmed) return;
    const profile: SettingsProfile = {
      id: `prof_${Date.now()}`,
      name: trimmed,
      createdAt: new Date().toISOString(),
      settings: JSON.parse(JSON.stringify(this.value)),
    };
    this.profiles = [profile, ...this.profiles.filter((p) => p.name.toLowerCase() !== trimmed.toLowerCase())];
    try {
      localStorage.setItem(PROFILES_KEY, JSON.stringify(this.profiles));
    } catch {
      // Ignore
    }
  }

  loadProfile(id: string) {
    const p = this.profiles.find((item) => item.id === id);
    if (!p) return;
    this.value = deepMergeSettings(createDefaultSettings(), p.settings);
    this.persist();
  }

  deleteProfile(id: string) {
    this.profiles = this.profiles.filter((item) => item.id !== id);
    try {
      localStorage.setItem(PROFILES_KEY, JSON.stringify(this.profiles));
    } catch {
      // Ignore
    }
  }

  exportJson(): string {
    return JSON.stringify(
      {
        app: "SoulCrate",
        exportedAt: new Date().toISOString(),
        settings: this.value,
        profiles: this.profiles,
      },
      null,
      2,
    );
  }

  importJson(text: string): { ok: boolean; error?: string } {
    try {
      const parsed = JSON.parse(text);
      const incoming = parsed?.settings ?? parsed;
      if (!incoming || typeof incoming !== "object") {
        return { ok: false, error: "El archivo JSON no contiene un objeto de configuración válido." };
      }
      this.value = deepMergeSettings(createDefaultSettings(), incoming);
      if (Array.isArray(parsed?.profiles)) {
        this.profiles = parsed.profiles;
        localStorage.setItem(PROFILES_KEY, JSON.stringify(this.profiles));
      }
      this.persist();
      return { ok: true };
    } catch (e) {
      return { ok: false, error: e instanceof Error ? e.message : "Error al leer JSON" };
    }
  }
}

export const settingsStore = new SettingsStore();
