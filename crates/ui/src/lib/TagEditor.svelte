<script lang="ts">
  import {
    applyDiscogsRelease,
    applyTagActions,
    applyTagConvert,
    applyTagPatch,
    exportCoverArt,
    getDiscogsRelease,
    importCoverArt,
    inspectCoverArt,
    inspectTrackTags,
    openTagDirectory,
    planDiscogsRelease,
    previewCoverExport,
    previewCoverImport,
    previewCoverRemove,
    previewTagActions,
    previewTagConvert,
    previewTagPatch,
    removeCoverArt,
    searchDiscogsReleases,
    undoTagBatch,
  } from "./api";
  import type {
    ActionPreviewItem,
    ConvertMode,
    ConvertPreviewItem,
    CoverArtInfo,
    DiscogsRelease,
    DiscogsSearchResult,
    TagAction,
    TagFieldSummary,
    TrackTagRecord,
  } from "./types";
  import { confirmDialog } from "./confirm";
  import { settingsStore, type FindStrategy } from "./stores/settings.svelte";
  import TagConvertersPanel from "./tag_editor/TagConvertersPanel.svelte";
  import TagDiscogsPanel from "./tag_editor/TagDiscogsPanel.svelte";
  import TagExportModal from "./tag_editor/TagExportModal.svelte";

  interface Props {
    initialPaths?: string[];
  }

  let { initialPaths = [] }: Props = $props();

  function shortPath(path: string): string {
    const parts = path.split(/[\\/]/);
    return parts[parts.length - 1] || path;
  }

  function shortValue(value: string | null): string {
    if (value === null || value === "") return "(vacío)";
    return value.length > 120 ? `${value.slice(0, 117)}…` : value;
  }

  function parentPath(path: string): string {
    const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    return index >= 0 ? path.slice(0, index + 1) : "";
  }

  const PANEL_FIELDS: Array<{ key: string; label: string }> = [
    { key: "TITLE", label: "Título" },
    { key: "ARTIST", label: "Artista" },
    { key: "ALBUMARTIST", label: "Artista del álbum" },
    { key: "ALBUM", label: "Álbum" },
    { key: "DATE", label: "Año" },
    { key: "TRACKNUMBER", label: "Pista" },
    { key: "DISCNUMBER", label: "Disco" },
    { key: "GENRE", label: "Género" },
    { key: "Style", label: "Estilo" },
    { key: "LABEL", label: "Sello" },
    { key: "CATALOGNUMBER", label: "Catálogo #" },
    { key: "COUNTRY", label: "País" },
    { key: "DISCOGS_RELEASE_ID", label: "Discogs ID" },
    { key: "DISCOGS_FORMAT", label: "Formato Discogs" },
  ];

  let dirPath = $state("");
  let recursive = $state(false);
  let filterText = $state("");
  let loading = $state(false);
  let statusMsg = $state("Abre una carpeta o edita un álbum desde la biblioteca.");

  let files = $state<TrackTagRecord[]>([]);
  let selectedPaths = $state<Set<string>>(new Set());
  let selectionSummary = $state<Record<string, TagFieldSummary>>({});
  let dirtyFields = $state<Record<string, string>>({});
  let removedFields = $state<Set<string>>(new Set());

  let showExtendedModal = $state(false);
  let showExportModal = $state(false);
  let newExtKey = $state("");
  let newExtValue = $state("");

  let showConverterModal = $state(false);
  let convertMode = $state<ConvertMode>("tag_to_filename");
  let convertPattern = $state("$num(%track%,2) - %title%");
  let convertTargetField = $state("TITLE");
  let convertBaseDir = $state("");
  let convertPreviewItems = $state<ConvertPreviewItem[]>([]);
  let convertError = $state("");

  let coverInfo = $state<CoverArtInfo | null>(null);
  let coverImportPath = $state("");

  let showActionsModal = $state(false);
  let actionPreset = $state<"standard_clean" | "title_case" | "discogs_strip" | "autonumber">("autonumber");
  let autoStartTrack = $state(1);
  let autoPadWidth = $state(2);
  let autoSaveTotal = $state(true);
  let autoResetPerDir = $state(true);
  let autoDiscNumber = $state("");
  let autoTotalDiscs = $state("");
  let actionPreviewItems = $state<ActionPreviewItem[]>([]);
  let actionError = $state("");

  let showDiscogsModal = $state(false);
  let discogsArtist = $state("");
  let discogsAlbum = $state("");
  let discogsYear = $state("");
  let discogsReleaseIdInput = $state("");
  let discogsResults = $state<DiscogsSearchResult[]>([]);
  let selectedRelease = $state<DiscogsRelease | null>(null);
  let discogsUseStyleAsGenre = $state(true);
  let discogsEmbedCover = $state(true);
  let discogsError = $state("");

  function openDiscogsModal() {
    const sum = selectionSummary;
    discogsArtist =
      sum["ALBUMARTIST"]?.state === "same"
        ? sum["ALBUMARTIST"].value
        : sum["ARTIST"]?.state === "same"
          ? sum["ARTIST"].value
          : "";
    discogsAlbum = sum["ALBUM"]?.state === "same" ? sum["ALBUM"].value : "";
    discogsYear = sum["DATE"]?.state === "same" ? sum["DATE"].value : "";
    discogsReleaseIdInput =
      sum["DISCOGS_RELEASE_ID"]?.state === "same" ? sum["DISCOGS_RELEASE_ID"].value : "";
    discogsResults = [];
    selectedRelease = null;
    discogsError = "";
    showDiscogsModal = true;
  }

  async function runDiscogsSearch() {
    loading = true;
    discogsError = "";
    try {
      const y = discogsYear.trim() ? Number(discogsYear.trim()) : null;
      discogsResults = await searchDiscogsReleases({
        artist: discogsArtist.trim(),
        album: discogsAlbum.trim(),
        year: y && !Number.isNaN(y) ? y : null,
      });
    } catch (e) {
      discogsError = String(e);
    } finally {
      loading = false;
    }
  }

  async function loadDiscogsReleaseById(id: number) {
    if (!id || Number.isNaN(id)) return;
    loading = true;
    discogsError = "";
    try {
      selectedRelease = await getDiscogsRelease(id);
    } catch (e) {
      discogsError = String(e);
    } finally {
      loading = false;
    }
  }

  async function runDiscogsApply() {
    if (!selectedRelease) return;
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    loading = true;
    discogsError = "";
    try {
      const plan = await planDiscogsRelease({
        release_id: selectedRelease.release_id,
        file_paths: targets,
        embed_cover: discogsEmbedCover,
        cover_url: selectedRelease.cover_url,
        use_style_as_genre: discogsUseStyleAsGenre,
      });
      const confirmed = await confirmDialog({
        title: "Aplicar etiquetas de Discogs",
        message: `${plan.description}. Se guardará una copia de seguridad antes de escribir.`,
        details: [
          ...targets.map((path) => `Archivo: ${path}`),
          `Carátula: ${discogsEmbedCover ? "embeber" : "no embeber"}`,
          `Style como GENRE: ${discogsUseStyleAsGenre ? "sí" : "no"}`,
        ],
        confirmLabel: "Aplicar plan",
      });
      if (!confirmed) {
        statusMsg = `Plan ${plan.plan_id} preparado (sin aplicar).`;
        return;
      }
      const report = await applyDiscogsRelease(plan.plan_id);
      const refreshed = await inspectTrackTags(files.map((f) => f.file_path));
      applyInspection(refreshed.files);
      selectedPaths = new Set(targets);
      recomputeSummary();
      statusMsg =
        `Discogs aplicado a ${report.applied_files} archivo(s)` +
        (report.embedded_cover ? " · carátula embebida" : "") +
        (report.reindexed_dirs > 0 ? ` · ${report.reindexed_dirs} carpeta(s) reindexada(s)` : "") +
        (report.errors.length > 0 ? ` · Errores: ${report.errors.join("; ")}` : ".");
      showDiscogsModal = false;
    } catch (e) {
      discogsError = String(e);
    } finally {
      loading = false;
    }
  }

  async function refreshCoverPreview() {
    const first = files.find((f) => selectedPaths.has(f.file_path));
    if (!first) {
      coverInfo = null;
      return;
    }
    try {
      coverInfo = await inspectCoverArt(first.file_path);
    } catch {
      coverInfo = null;
    }
  }

  function buildSelectedActions(): TagAction[] {
    if (actionPreset === "standard_clean") {
      return [
        { type: "replace", field: "_ALL", from: "%20", to: " ", case_sensitive: false },
        { type: "replace", field: "_ALL", from: "_", to: " ", case_sensitive: true },
        { type: "replace", field: "_ALL", from: "Feat.", to: "feat.", case_sensitive: false },
      ];
    }
    if (actionPreset === "title_case") {
      return [
        { type: "case_conversion", field: "TITLE", mode: "title_preserve_upper" },
        { type: "case_conversion", field: "ALBUM", mode: "title_preserve_upper" },
      ];
    }
    if (actionPreset === "discogs_strip") {
      return [
        { type: "regex_replace", field: "ARTIST", pattern: "\\s*\\(\\d+\\)$", replacement: "" },
        { type: "regex_replace", field: "ALBUMARTIST", pattern: "\\s*\\(\\d+\\)$", replacement: "" },
      ];
    }
    return [
      {
        type: "auto_number",
        start_track: Number(autoStartTrack) || 1,
        pad_width: Number(autoPadWidth) || 2,
        save_total_tracks: autoSaveTotal,
        reset_per_dir: autoResetPerDir,
        disc_number: autoDiscNumber.trim() ? Number(autoDiscNumber) : null,
        total_discs: autoTotalDiscs.trim() ? Number(autoTotalDiscs) : null,
      },
    ];
  }

  async function runActionsPreview() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    loading = true;
    actionError = "";
    try {
      const res = await previewTagActions({
        file_paths: targets,
        actions: buildSelectedActions(),
      });
      actionPreviewItems = res.items;
    } catch (e) {
      actionError = String(e);
      actionPreviewItems = [];
    } finally {
      loading = false;
    }
  }

  async function runActionsApply() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    loading = true;
    actionError = "";
    try {
      const preview = await previewTagActions({
        file_paths: targets,
        actions: buildSelectedActions(),
      });
      const pending = preview.items.filter(
        (item) => Object.keys(item.set_fields).length > 0 || item.remove_fields.length > 0,
      ).length;
      if (pending === 0) {
        actionError = "No hay cambios que aplicar.";
        return;
      }
      const details = preview.items.flatMap((item) => {
        const lines: string[] = [];
        for (const [field, value] of Object.entries(item.set_fields)) {
          lines.push(`${shortPath(item.file_path)} · ${field} = ${shortValue(value)}`);
        }
        for (const field of item.remove_fields) {
          lines.push(`${shortPath(item.file_path)} · quitar ${field}`);
        }
        return lines;
      });
      const confirmed = await confirmDialog({
        title: "Aplicar acciones de etiquetas",
        message: `Se aplicarán acciones a ${pending} archivo(s) con copia de seguridad previa.`,
        details,
        confirmLabel: "Aplicar acciones",
      });
      if (!confirmed) return;
      const report = await applyTagActions(preview.plan_id);
      const refreshed = await inspectTrackTags(files.map((f) => f.file_path));
      applyInspection(refreshed.files);
      selectedPaths = new Set(targets);
      recomputeSummary();
      statusMsg = `Acciones aplicadas a ${report.applied_files} archivo(s).`;
      showActionsModal = false;
    } catch (e) {
      actionError = String(e);
    } finally {
      loading = false;
    }
  }

  async function handleUndo() {
    const confirmed = await confirmDialog({
      title: "Deshacer último plan de etiquetas",
      message: "Se restaurarán las copias de seguridad del último plan aplicado.",
      details: [
        "No se sobrescribirán archivos que hayan cambiado después del apply.",
        "La escritura global y la raíz del archivo deben estar habilitadas.",
      ],
      confirmLabel: "Deshacer",
      danger: true,
    });
    if (!confirmed) return;
    loading = true;
    try {
      const report = await undoTagBatch();
      const refreshed = await inspectTrackTags(files.map((f) => f.file_path));
      const prevSel = new Set(selectedPaths);
      applyInspection(refreshed.files);
      selectedPaths = prevSel;
      recomputeSummary();
      statusMsg = `Deshecho: ${report.restored_files} archivo(s) restaurado(s).`;
    } catch (e) {
      statusMsg = `Undo: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  async function handleImportCover() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0 || !coverImportPath.trim()) return;
    loading = true;
    try {
      const plan = await previewCoverImport(targets, coverImportPath.trim());
      const confirmed = await confirmDialog({
        title: "Importar carátula",
        message: `${plan.description}. Se guardará copia de seguridad antes de escribir.`,
        details: targets.map((path) => `Archivo: ${path}`),
        confirmLabel: "Importar carátula",
      });
      if (!confirmed) return;
      const report = await importCoverArt(plan.plan_id);
      await refreshCoverPreview();
      statusMsg = `Carátula importada en ${report.updated_files} archivo(s).`;
    } catch (e) {
      statusMsg = `Error carátula: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  async function handleExportCover() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    loading = true;
    try {
      const plan = await previewCoverExport(targets, "Cover.jpg");
      const confirmed = await confirmDialog({
        title: "Exportar carátula",
        message: `${plan.description}. Se creará Cover.jpg junto a cada archivo.`,
        details: targets.map((path) => `Destino: ${parentPath(path)}Cover.jpg`),
        confirmLabel: "Exportar",
      });
      if (!confirmed) return;
      const report = await exportCoverArt(plan.plan_id);
      statusMsg = `Exportada(s) ${report.exported_paths.length} carátula(s) a Cover.jpg.`;
    } catch (e) {
      statusMsg = `Error exportando carátula: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  async function handleRemoveCover() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    loading = true;
    try {
      const plan = await previewCoverRemove(targets);
      if (settingsStore.value.behavior.confirmOnRemoveTags) {
        const confirmed = await confirmDialog({
          title: "Eliminar carátula",
          message: `${plan.description}. Se guardará una copia de seguridad previa.`,
          details: targets.map((path) => `Archivo: ${path}`),
          confirmLabel: "Eliminar carátula",
          danger: true,
        });
        if (!confirmed) return;
      }
      const report = await removeCoverArt(plan.plan_id);
      await refreshCoverPreview();
      statusMsg = `Carátula eliminada de ${report.updated_files} archivo(s).`;
    } catch (e) {
      statusMsg = `Error eliminando carátula: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  const CONVERTER_PRESETS: Record<ConvertMode, Array<{ label: string; pattern: string }>> = {
    tag_to_filename: [
      { label: "01 - Título", pattern: "$num(%track%,2) - %title%" },
      {
        label: "NAS completo",
        pattern: "%genre%/%albumartist%/[%year%. ]%album%/$num(%track%,2) - %title%",
      },
      { label: "Disco-Pista - Título", pattern: "%disc%-$num(%track%,2) - %title%" },
    ],
    filename_to_tag: [
      { label: "Pista - Título", pattern: "%track% - %title%" },
      {
        label: "NAS completo",
        pattern: "%genre%/%albumartist%/%year%. %album%/%track% - %title%",
      },
      { label: "Artista - Título", pattern: "%artist% - %title%" },
    ],
    tag_to_tag: [
      { label: "Title Case ($caps2)", pattern: "$caps2(%title%)" },
      { label: "Copiar Style → GENRE", pattern: "%style%" },
      { label: "Limpiar sufijo (n) artista", pattern: "$regexp(%artist%,'\\s*\\(\\d+\\)$',)" },
    ],
  };

  function openConverter(mode: ConvertMode = "tag_to_filename") {
    convertMode = mode;
    convertPattern = CONVERTER_PRESETS[mode][0].pattern;
    convertPreviewItems = [];
    convertError = "";
    showConverterModal = true;
  }

  function switchConvertMode(mode: ConvertMode) {
    convertMode = mode;
    convertPattern = CONVERTER_PRESETS[mode][0].pattern;
    convertPreviewItems = [];
    convertError = "";
  }

  async function runConvertPreview() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    loading = true;
    convertError = "";
    try {
      const res = await previewTagConvert({
        mode: convertMode,
        file_paths: targets,
        pattern: convertPattern,
        target_field: convertMode === "tag_to_tag" ? convertTargetField : null,
        base_dir: convertMode === "tag_to_filename" && convertBaseDir.trim() ? convertBaseDir.trim() : null,
      });
      convertPreviewItems = res.items;
    } catch (e) {
      convertError = String(e);
      convertPreviewItems = [];
    } finally {
      loading = false;
    }
  }

  async function runConvertApply() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    loading = true;
    convertError = "";
    try {
      const preview = await previewTagConvert({
        mode: convertMode,
        file_paths: targets,
        pattern: convertPattern,
        target_field: convertMode === "tag_to_tag" ? convertTargetField : null,
        base_dir: convertMode === "tag_to_filename" && convertBaseDir.trim() ? convertBaseDir.trim() : null,
      });
      const applyCount = preview.items.filter((item) => item.matched && !item.warning).length;
      if (applyCount === 0) {
        convertError = "No hay archivos que coincidan con el patrón.";
        return;
      }
      const details = preview.items
        .filter((item) => item.matched && !item.warning)
        .flatMap((item) => {
          const lines: string[] = [];
          if (item.new_path) {
            lines.push(
              `${shortPath(item.file_path)} → ${item.new_path}`,
            );
          }
          for (const [field, value] of Object.entries(item.set_fields)) {
            lines.push(`${shortPath(item.file_path)} · ${field} = ${shortValue(value)}`);
          }
          return lines;
        });
      const confirmed = await confirmDialog({
        title: "Aplicar conversión",
        message: `Se aplicará la conversión a ${applyCount} archivo(s) con copia de seguridad previa.`,
        details,
        confirmLabel: "Aplicar conversión",
      });
      if (!confirmed) return;
      const report = await applyTagConvert(preview.plan_id);

      const renamedMap = new Map<string, string>();
      for (const item of preview.items) {
        if (item.matched && !item.warning && item.new_path) {
          renamedMap.set(item.file_path, item.new_path);
        }
      }
      const nextAllPaths = files.map((f) => renamedMap.get(f.file_path) ?? f.file_path);
      const nextSelPaths = targets.map((p) => renamedMap.get(p) ?? p);

      const refreshed = await inspectTrackTags(nextAllPaths);
      applyInspection(refreshed.files);
      selectedPaths = new Set(nextSelPaths);
      recomputeSummary();

      statusMsg =
        `Conversión aplicada: ${report.applied_files} archivo(s), ${report.skipped_files} omitido(s)` +
        (report.reindexed_dirs > 0 ? ` · ${report.reindexed_dirs} carpeta(s) reindexada(s)` : "") +
        (report.errors.length > 0 ? ` · Errores: ${report.errors.join("; ")}` : ".");
      showConverterModal = false;
    } catch (e) {
      convertError = String(e);
    } finally {
      loading = false;
    }
  }

  let findStrategy = $state<FindStrategy>(settingsStore.value.behavior.defaultFindStrategy);
  let findCaseSensitive = $state<boolean>(settingsStore.value.behavior.findCaseSensitive);
  let filterRegexError = $state("");

  const visibleColumns = $derived(
    settingsStore.value.tables.columns.filter((c) => c.visible),
  );

  function formatColumnValue(rec: TrackTagRecord, expr: string): string {
    const m = rec.metadata;
    const ext = rec.extended_tags;
    const lookup = (token: string): string => {
      const k = token.toLowerCase();
      switch (k) {
        case "_filename":
        case "_filename_ext":
          return rec.file_name;
        case "_folderpath":
        case "_path":
          return parentPath(rec.file_path);
        case "track":
        case "tracknumber":
          return m.track_number != null ? String(m.track_number) : "";
        case "disc":
        case "discnumber":
          return m.disc_number != null ? String(m.disc_number) : "";
        case "title":
          return m.title ?? "";
        case "artist":
          return m.artist ?? "";
        case "albumartist":
          return m.album_artist ?? (ext["ALBUMARTIST"]?.[0] ?? "");
        case "album":
          return m.album ?? "";
        case "year":
        case "date":
          return m.year != null ? String(m.year) : (ext["DATE"]?.[0] ?? "");
        case "genre":
          return m.genre ?? "";
        case "style":
          return m.style ?? (ext["STYLE"]?.[0] ?? ext["Style"]?.[0] ?? "");
        case "label":
          return m.label ?? (ext["LABEL"]?.[0] ?? "");
        case "_codec":
          return m.format;
        case "_bitrate":
          return m.bitrate_kbps != null ? `${m.bitrate_kbps} kbps` : "";
        case "_length": {
          if (m.duration_ms == null) return "";
          const totalSec = Math.floor(m.duration_ms / 1000);
          const min = Math.floor(totalSec / 60);
          const sec = totalSec % 60;
          return `${min}:${sec.toString().padStart(2, "0")}`;
        }
        default: {
          const upper = token.toUpperCase();
          return (ext[token] ?? ext[upper] ?? []).join("; ");
        }
      }
    };
    const out = expr.replace(/%([a-zA-Z0-9_]+)%/g, (_, tok) => lookup(tok)).trim();
    return out || "—";
  }

  function escapeRegex(s: string): string {
    return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }

  function matchesStrategy(value: string, query: string, strategy: FindStrategy, caseSensitive: boolean): boolean {
    if (strategy === "regex") {
      try {
        const re = new RegExp(query, caseSensitive ? "" : "i");
        return re.test(value);
      } catch {
        return false;
      }
    }
    const v = caseSensitive ? value : value.toLowerCase();
    const q = caseSensitive ? query : query.toLowerCase();
    switch (strategy) {
      case "begins_with":
        return v.startsWith(q);
      case "ends_with":
        return v.endsWith(q);
      case "matches_content":
        return v === q;
      case "matches_word": {
        const re = new RegExp(`\\b${escapeRegex(query)}\\b`, caseSensitive ? "" : "i");
        return re.test(value);
      }
      case "contains":
      default:
        return v.includes(q);
    }
  }

  const filteredFiles = $derived.by(() => {
    const q = filterText.trim();
    filterRegexError = "";
    if (!q) return files;
    if (findStrategy === "regex") {
      try {
        new RegExp(q, findCaseSensitive ? "" : "i");
      } catch (e) {
        filterRegexError = e instanceof Error ? e.message : "Regex inválida";
        return [];
      }
    }
    return files.filter((f) => {
      const m = f.metadata;
      const fields = [
        f.file_name,
        m.title ?? "",
        m.artist ?? "",
        m.album ?? "",
        m.genre ?? "",
        m.style ?? "",
        m.label ?? "",
      ];
      return fields.some((val) => matchesStrategy(val, q, findStrategy, findCaseSensitive));
    });
  });

  const visiblePanelFields = $derived(
    settingsStore.value.tagPanel.fields.filter((f) => f.visible),
  );
  const customGenres = $derived(settingsStore.value.tagsAndFiles.customGenres);
  const showTagPanelCover = $derived(settingsStore.value.tagPanel.showCover);

  function recomputeSummary() {
    const selected = files.filter((f) => selectedPaths.has(f.file_path));
    const keys = new Set<string>(
      settingsStore.value.tagPanel.fields.map((f) => f.key),
    );
    for (const rec of selected) {
      for (const k of Object.keys(rec.extended_tags)) {
        keys.add(k);
      }
    }

    const next: Record<string, TagFieldSummary> = {};
    if (selected.length === 0) {
      for (const k of keys) next[k] = { state: "empty" };
      selectionSummary = next;
      return;
    }

    for (const k of keys) {
      let first: string | null = null;
      let allEmpty = true;
      let varies = false;

      for (let i = 0; i < selected.length; i++) {
        const val = (selected[i].extended_tags[k] ?? []).join("; ").trim();
        if (!val) {
          if (first !== null) {
            varies = true;
            break;
          }
        } else {
          allEmpty = false;
          if (first === null) {
            if (i > 0) {
              varies = true;
              break;
            }
            first = val;
          } else if (first !== val) {
            varies = true;
            break;
          }
        }
      }

      if (allEmpty) {
        next[k] = { state: "empty" };
      } else if (varies) {
        next[k] = { state: "varies" };
      } else if (first !== null) {
        next[k] = { state: "same", value: first };
      } else {
        next[k] = { state: "empty" };
      }
    }

    selectionSummary = next;
    void refreshCoverPreview();
  }

  function applyInspection(nextFiles: TrackTagRecord[]) {
    files = nextFiles;
    selectedPaths = new Set(nextFiles.map((f) => f.file_path));
    dirtyFields = {};
    removedFields = new Set();
    recomputeSummary();
  }

  async function loadDirectory() {
    if (!dirPath.trim()) return;
    loading = true;
    statusMsg = "Leyendo etiquetas...";
    try {
      const res = await openTagDirectory(dirPath.trim(), recursive);
      applyInspection(res.files);
      statusMsg = `${res.files.length} archivo(s) cargados.`;
    } catch (e) {
      statusMsg = `Error: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  async function loadPaths(paths: string[]) {
    if (paths.length === 0) return;
    loading = true;
    statusMsg = "Cargando pistas seleccionadas...";
    try {
      const res = await inspectTrackTags(paths);
      applyInspection(res.files);
      if (res.files.length > 0 && !dirPath) {
        const first = res.files[0].file_path;
        const idx = first.lastIndexOf("/");
        if (idx > 0) dirPath = first.slice(0, idx);
      }
      statusMsg = `${res.files.length} pista(s) cargadas desde la biblioteca.`;
    } catch (e) {
      statusMsg = `Error: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (initialPaths.length > 0) {
      void loadPaths(initialPaths);
    }
  });

  function toggleFile(path: string) {
    const next = new Set(selectedPaths);
    if (next.has(path)) {
      next.delete(path);
    } else {
      next.add(path);
    }
    selectedPaths = next;
    dirtyFields = {};
    removedFields = new Set();
    recomputeSummary();
  }

  function selectAll() {
    selectedPaths = new Set(filteredFiles.map((f) => f.file_path));
    dirtyFields = {};
    removedFields = new Set();
    recomputeSummary();
  }

  function selectNone() {
    selectedPaths = new Set();
    dirtyFields = {};
    removedFields = new Set();
    recomputeSummary();
  }

  function fieldDisplayValue(key: string): string {
    if (removedFields.has(key)) return "";
    if (key in dirtyFields) return dirtyFields[key];
    const sum = selectionSummary[key];
    if (sum && sum.state === "same") return sum.value;
    return "";
  }

  function fieldPlaceholder(key: string): string {
    if (removedFields.has(key)) return "< eliminar >";
    const sum = selectionSummary[key];
    if (sum && sum.state === "varies" && !(key in dirtyFields)) {
      return "< mantener >";
    }
    return "";
  }

  function onFieldInput(key: string, value: string) {
    const nextRemoved = new Set(removedFields);
    nextRemoved.delete(key);
    removedFields = nextRemoved;
    dirtyFields = { ...dirtyFields, [key]: value };
  }

  function toggleRemoveField(key: string) {
    const next = new Set(removedFields);
    if (next.has(key)) {
      next.delete(key);
    } else {
      next.add(key);
      const copy = { ...dirtyFields };
      delete copy[key];
      dirtyFields = copy;
    }
    removedFields = next;
  }

  function addExtendedField() {
    const k = newExtKey.trim();
    if (!k) return;
    onFieldInput(k, newExtValue);
    if (!(k in selectionSummary)) {
      selectionSummary = { ...selectionSummary, [k]: { state: "same", value: newExtValue } };
    }
    newExtKey = "";
    newExtValue = "";
  }

  async function saveChanges() {
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) {
      statusMsg = "Selecciona al menos un archivo.";
      return;
    }
    if (Object.keys(dirtyFields).length === 0 && removedFields.size === 0) {
      statusMsg = "No hay cambios pendientes.";
      return;
    }

    loading = true;
    statusMsg = "Preparando vista previa...";
    try {
      const preview = await previewTagPatch({
        file_paths: targets,
        set_fields: dirtyFields,
        remove_fields: Array.from(removedFields),
      });
      const changedFiles = preview.items.filter((item) => item.changes.length > 0).length;
      if (changedFiles === 0) {
        statusMsg = "No hay cambios reales que aplicar.";
        return;
      }
      const totalChanges = preview.items.reduce((sum, item) => sum + item.changes.length, 0);
      const details = preview.items.flatMap((item) =>
        item.changes.map(
          (change) =>
            `${shortPath(item.file_path)} · ${change.field}: ${shortValue(change.before)} → ${shortValue(change.after)}`,
        ),
      );
      const confirmed = await confirmDialog({
        title: "Guardar etiquetas",
        message: `Se modificarán ${changedFiles} archivo(s) (${totalChanges} campo(s)). Se guardará una copia de seguridad previa.`,
        details,
        confirmLabel: "Guardar cambios",
      });
      if (!confirmed) {
        statusMsg = "Cambios no aplicados.";
        return;
      }
      statusMsg = "Guardando etiquetas...";
      const report = await applyTagPatch(preview.plan_id);
      const refreshed = await inspectTrackTags(files.map((f) => f.file_path));
      applyInspection(refreshed.files);
      selectedPaths = new Set(targets);
      recomputeSummary();
      statusMsg =
        `Guardados ${report.updated_files} archivo(s)` +
        (report.reindexed_dirs > 0 ? ` · ${report.reindexed_dirs} carpeta(s) reindexada(s) en FTS5` : "") +
        (report.errors.length > 0 ? ` · Errores: ${report.errors.join("; ")}` : ".");
      showExtendedModal = false;
      showExportModal = false;
    } catch (e) {
      statusMsg = `Error al guardar: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      showExtendedModal = false;
      showExportModal = false;
      showConverterModal = false;
      showActionsModal = false;
      showDiscogsModal = false;
      return;
    }
    if (e.ctrlKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveChanges();
    } else if (e.ctrlKey && e.key.toLowerCase() === "z") {
      const activeTag = document.activeElement?.tagName;
      if (activeTag !== "INPUT" && activeTag !== "TEXTAREA") {
        e.preventDefault();
        void handleUndo();
      }
    } else if (e.altKey && selectedPaths.size > 0) {
      const k = e.key.toLowerCase();
      if (k === "t") {
        e.preventDefault();
        showExtendedModal = true;
      } else if (k === "1") {
        e.preventDefault();
        openConverter("tag_to_filename");
      } else if (k === "2") {
        e.preventDefault();
        openConverter("filename_to_tag");
      } else if (k === "5") {
        e.preventDefault();
        openConverter("tag_to_tag");
      } else if (k === "6") {
        e.preventDefault();
        actionPreviewItems = [];
        actionError = "";
        showActionsModal = true;
      } else if (k === "d") {
        e.preventDefault();
        openDiscogsModal();
      }
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="tag-editor">
  <header class="view-head">
    <div>
      <p class="eyebrow">Etiquetado</p>
      <h2 class="view-title">Editor de etiquetas</h2>
    </div>
  </header>

  <header class="toolbar">
    {#if settingsStore.value.tagPanel.showFolderBar}
      <input
        class="dir-input"
        type="text"
        bind:value={dirPath}
        placeholder="/ruta/a/carpeta/de/musica (ej. /run/user/1000/gvfs/...)"
      />
      <label class="chk">
        <input type="checkbox" bind:checked={recursive} />
        Recursivo
      </label>
      <button onclick={loadDirectory} disabled={loading}>Abrir carpeta</button>
    {/if}
    <button class="secondary" onclick={handleUndo} disabled={loading}>Deshacer</button>
    <select class="filter-strategy" bind:value={findStrategy} title="Estrategia de búsqueda">
      <option value="contains">Contiene</option>
      <option value="begins_with">Empieza con</option>
      <option value="ends_with">Termina con</option>
      <option value="matches_content">Exacto</option>
      <option value="matches_word">Palabra</option>
      <option value="regex">Regex</option>
    </select>
    <button
      type="button"
      class="secondary case-btn"
      class:active-case={findCaseSensitive}
      title="Distinguir mayúsculas y minúsculas"
      onclick={() => (findCaseSensitive = !findCaseSensitive)}
    >
      Aa
    </button>
    <input
      class="filter-input"
      type="search"
      bind:value={filterText}
      placeholder={findStrategy === "regex" ? "Regex (ej. ^0[1-3])" : "Filtrar lista..."}
    />
  </header>
  {#if filterRegexError}
    <div class="status-line regex-error">Regex inválida: {filterRegexError}</div>
  {/if}

  <div class="status-line">{statusMsg}</div>

  <div class="workspace">
    <aside class="tag-panel">
      <div class="panel-header">
        <h3>Tag Panel ({selectedPaths.size} sel.)</h3>
        <div class="panel-actions">
          <button class="secondary" title="Discogs (Alt+D)" onclick={openDiscogsModal} disabled={selectedPaths.size === 0}>
            Discogs
          </button>
          <button class="secondary" title="Acciones / Auto-num (Alt+6)" onclick={() => { actionPreviewItems = []; actionError = ""; showActionsModal = true; }} disabled={selectedPaths.size === 0}>
            Acciones
          </button>
          <button class="secondary" title="Conversores (Alt+1/2/5)" onclick={() => openConverter("tag_to_filename")} disabled={selectedPaths.size === 0}>
            Conversores
          </button>
          <button class="secondary" title="Etiquetas Extendidas (Alt+T)" onclick={() => (showExtendedModal = true)} disabled={selectedPaths.size === 0}>
            Extendidas
          </button>
          <button class="secondary" title="Exportar y grupos de acciones (Ctrl+E)" onclick={() => (showExportModal = true)} disabled={files.length === 0}>
            Exportar
          </button>
        </div>
      </div>

      {#if showTagPanelCover}
      <div class="cover-box">
        {#if coverInfo}
          <img
            class="cover-thumb"
            src={`data:${coverInfo.mime_type};base64,${coverInfo.data_base64}`}
            alt="Carátula"
          />
          <div class="cover-meta">{coverInfo.mime_type} · {Math.round(coverInfo.size_bytes / 1024)} KB</div>
        {:else}
          <div class="cover-empty">Sin carátula embebida</div>
        {/if}
        <div class="cover-controls">
          <input type="text" bind:value={coverImportPath} placeholder="/ruta/a/Cover.jpg" />
          <div class="cover-btns">
            <button class="secondary chip" onclick={handleImportCover} disabled={loading || selectedPaths.size === 0}>Importar</button>
            <button class="secondary chip" onclick={handleExportCover} disabled={loading || selectedPaths.size === 0}>Exportar</button>
            <button class="danger chip" onclick={handleRemoveCover} disabled={loading || selectedPaths.size === 0}>Quitar</button>
          </div>
        </div>
      </div>
      {/if}

      <div class="fields-list">
        {#each visiblePanelFields as field (field.key)}
          <label class="field-row">
            <span>{field.label}</span>
            {#if field.type === "multiline"}
              <textarea
                rows={field.rows || 3}
                value={fieldDisplayValue(field.key)}
                placeholder={fieldPlaceholder(field.key)}
                oninput={(e) => onFieldInput(field.key, e.currentTarget.value)}
              ></textarea>
            {:else if field.type === "select"}
              <input
                type="text"
                list={`sc-list-${field.key}`}
                value={fieldDisplayValue(field.key)}
                placeholder={fieldPlaceholder(field.key)}
                oninput={(e) => onFieldInput(field.key, e.currentTarget.value)}
              />
              <datalist id={`sc-list-${field.key}`}>
                {#each field.key.toUpperCase() === "GENRE" && customGenres.length > 0 ? customGenres : field.customValues as opt (opt)}
                  <option value={opt}></option>
                {/each}
              </datalist>
            {:else}
              <input
                type="text"
                value={fieldDisplayValue(field.key)}
                placeholder={fieldPlaceholder(field.key)}
                oninput={(e) => onFieldInput(field.key, e.currentTarget.value)}
              />
            {/if}
          </label>
        {/each}
      </div>

      <button class="primary save-btn" title="Guardar cambios (Ctrl+S)" onclick={saveChanges} disabled={loading || selectedPaths.size === 0}>
        Guardar cambios (Ctrl+S)
      </button>
    </aside>

    <section class="grid-pane">
      <div class="selection-bar">
        <button class="secondary" onclick={selectAll}>Todos</button>
        <button class="secondary" onclick={selectNone}>Ninguno</button>
        <span>{filteredFiles.length} de {files.length} archivos</span>
      </div>

      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th style:width="32px"></th>
              {#each visibleColumns as col (col.id)}
                <th
                  style:width={`${col.width}px`}
                  style:text-align={col.align}
                >
                  {col.label}
                </th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each filteredFiles as rec (rec.file_path)}
              <tr class:selected={selectedPaths.has(rec.file_path)}>
                <td>
                  <input
                    type="checkbox"
                    checked={selectedPaths.has(rec.file_path)}
                    onchange={() => toggleFile(rec.file_path)}
                  />
                </td>
                {#each visibleColumns as col (col.id)}
                  <td
                    class:mono={col.id === "filename" || col.id === "path" || col.id === "codec"}
                    style:text-align={col.align}
                  >
                    {formatColumnValue(rec, col.expr)}
                  </td>
                {/each}
              </tr>
            {:else}
              <tr>
                <td colspan={visibleColumns.length + 1} class="empty">No hay archivos cargados.</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>
  </div>
</div>

{#if showExportModal}
  <TagExportModal
    files={selectedPaths.size > 0 ? files.filter((f) => selectedPaths.has(f.file_path)) : filteredFiles}
    baseDir={dirPath}
    onClose={() => (showExportModal = false)}
    onRunActions={async (actions, groupName) => {
      const targets = Array.from(selectedPaths);
      if (targets.length === 0) {
        statusMsg = "Selecciona al menos un archivo para ejecutar el grupo.";
        return;
      }
      loading = true;
      try {
        const preview = await previewTagActions({ file_paths: targets, actions });
        const changed = preview.items.filter(
          (i) => Object.keys(i.set_fields).length > 0 || i.remove_fields.length > 0,
        ).length;
        if (changed === 0) {
          statusMsg = `El grupo «${groupName}» no produjo cambios.`;
          return;
        }
        if (settingsStore.value.behavior.confirmOnActionWarning) {
          const ok = await confirmDialog({
            title: `Ejecutar grupo: ${groupName}`,
            message: `Se modificarán ${changed} archivo(s). Se creará una copia de seguridad previa.`,
            confirmLabel: "Aplicar grupo",
          });
          if (!ok) return;
        }
        const report = await applyTagActions(preview.plan_id);
        const refreshed = await inspectTrackTags(files.map((f) => f.file_path));
        applyInspection(refreshed.files);
        statusMsg = `Grupo «${groupName}» aplicado: ${report.applied_files} archivo(s) actualizado(s).`;
      } catch (e) {
        statusMsg = `Error ejecutando grupo: ${String(e)}`;
      } finally {
        loading = false;
      }
    }}
  />
{/if}

{#if showExtendedModal}
  <div class="modal-backdrop">
    <div class="modal">
      <div class="modal-header">
        <h3>Etiquetas Extendidas ({selectedPaths.size} archivo(s))</h3>
        <button class="secondary" onclick={() => (showExtendedModal = false)}>Cerrar</button>
      </div>

      <div class="ext-table-wrap">
        <table>
          <thead>
            <tr>
              <th>Campo</th>
              <th>Valor</th>
              <th>Acción</th>
            </tr>
          </thead>
          <tbody>
            {#each Object.keys(selectionSummary).sort() as key (key)}
              <tr>
                <td class="mono">{key}</td>
                <td>
                  <input
                    type="text"
                    value={fieldDisplayValue(key)}
                    placeholder={fieldPlaceholder(key)}
                    oninput={(e) => onFieldInput(key, e.currentTarget.value)}
                  />
                </td>
                <td>
                  <button class="danger" onclick={() => toggleRemoveField(key)}>
                    {removedFields.has(key) ? "Restaurar" : "Eliminar"}
                  </button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>

      <div class="add-ext-row">
        <input type="text" bind:value={newExtKey} placeholder="Nuevo campo (ej. Style, COUNTRY)" />
        <input type="text" bind:value={newExtValue} placeholder="Valor" />
        <button onclick={addExtendedField}>Añadir</button>
      </div>

      <div class="modal-footer">
        <button class="primary" onclick={saveChanges} disabled={loading}>Aplicar a selección</button>
      </div>
    </div>
  </div>
{/if}

{#if showConverterModal}
  <TagConvertersPanel
    selectedCount={selectedPaths.size}
    {convertMode}
    bind:convertPattern
    bind:convertTargetField
    bind:convertBaseDir
    bind:convertPreviewItems
    {convertError}
    {loading}
    presets={CONVERTER_PRESETS}
    onClose={() => (showConverterModal = false)}
    onSwitchMode={switchConvertMode}
    onPreview={runConvertPreview}
    onApply={runConvertApply}
  />
{/if}

{#if showActionsModal}
  <div class="modal-backdrop">
    <div class="modal modal-wide">
      <div class="modal-header">
        <h3>Acciones y Auto-Numeración ({selectedPaths.size} archivo(s))</h3>
        <button class="secondary" onclick={() => (showActionsModal = false)}>Cerrar</button>
      </div>

      <div class="mode-tabs">
        <button
          class={actionPreset === "autonumber" ? "primary" : "secondary"}
          onclick={() => { actionPreset = "autonumber"; actionPreviewItems = []; }}
        >
          Auto-numeración (Ctrl+K)
        </button>
        <button
          class={actionPreset === "standard_clean" ? "primary" : "secondary"}
          onclick={() => { actionPreset = "standard_clean"; actionPreviewItems = []; }}
        >
          Limpieza estándar
        </button>
        <button
          class={actionPreset === "title_case" ? "primary" : "secondary"}
          onclick={() => { actionPreset = "title_case"; actionPreviewItems = []; }}
        >
          Title Case
        </button>
        <button
          class={actionPreset === "discogs_strip" ? "primary" : "secondary"}
          onclick={() => { actionPreset = "discogs_strip"; actionPreviewItems = []; }}
        >
          Limpiar sufijo Discogs (n)
        </button>
      </div>

      {#if actionPreset === "autonumber"}
        <div class="autonum-grid">
          <label class="field-row">
            <span>Pista inicial</span>
            <input type="text" bind:value={autoStartTrack} />
          </label>
          <label class="field-row">
            <span>Ceros (ancho)</span>
            <input type="text" bind:value={autoPadWidth} />
          </label>
          <label class="field-row">
            <span>Nº Disco (opcional)</span>
            <input type="text" bind:value={autoDiscNumber} placeholder="1" />
          </label>
          <label class="field-row">
            <span>Total Discos (opcional)</span>
            <input type="text" bind:value={autoTotalDiscs} placeholder="2" />
          </label>
          <label class="chk">
            <input type="checkbox" bind:checked={autoSaveTotal} />
            Guardar TRACKTOTAL
          </label>
          <label class="chk">
            <input type="checkbox" bind:checked={autoResetPerDir} />
            Reiniciar por carpeta
          </label>
        </div>
      {/if}

      {#if actionError}
        <div class="error-line">{actionError}</div>
      {/if}

      <div class="ext-table-wrap">
        <table>
          <thead>
            <tr>
              <th>Archivo</th>
              <th>Cambios propuestos</th>
            </tr>
          </thead>
          <tbody>
            {#each actionPreviewItems as item (item.file_path)}
              <tr>
                <td class="mono">{item.file_path.split("/").pop()}</td>
                <td class="mono">
                  {Object.entries(item.set_fields)
                    .map(([k, v]) => `${k}=${v}`)
                    .join(" · ") || "Sin cambios"}
                </td>
              </tr>
            {:else}
              <tr>
                <td colspan="2" class="empty">Pulsa "Vista previa" para ver los cambios antes de aplicar.</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>

      <div class="modal-footer">
        <button class="secondary" onclick={runActionsPreview} disabled={loading}>Vista previa</button>
        <button class="primary" onclick={runActionsApply} disabled={loading}>Aplicar acciones</button>
      </div>
    </div>
  </div>
{/if}

{#if showDiscogsModal}
  <TagDiscogsPanel
    selectedCount={selectedPaths.size}
    selectedFiles={files.filter((f) => selectedPaths.has(f.file_path))}
    bind:discogsArtist
    bind:discogsAlbum
    bind:discogsYear
    bind:discogsReleaseIdInput
    {discogsResults}
    {selectedRelease}
    bind:discogsUseStyleAsGenre
    bind:discogsEmbedCover
    {discogsError}
    {loading}
    onClose={() => (showDiscogsModal = false)}
    onSearch={runDiscogsSearch}
    onLoadReleaseById={loadDiscogsReleaseById}
    onApply={runDiscogsApply}
  />
{/if}

<style>
  .tag-editor {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    height: 100%;
    min-height: 0;
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: 0.55rem;
    align-items: center;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.6rem 0.7rem;
  }

  .dir-input {
    flex: 2;
    min-width: 200px;
  }

  .filter-input {
    flex: 1;
    min-width: 150px;
  }

  .chk {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.8rem;
    color: var(--text-secondary);
    user-select: none;
  }

  .status-line {
    font-size: 0.79rem;
    color: var(--text-secondary);
    min-height: 1.05rem;
  }

  .workspace {
    display: grid;
    grid-template-columns: 296px 1fr;
    gap: 1rem;
    min-height: 0;
    flex: 1;
  }

  .tag-panel {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.9rem;
    display: flex;
    flex-direction: column;
    gap: 0.7rem;
    overflow: auto;
    box-shadow: var(--shadow-sm);
  }
  .panel-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .panel-header h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.02rem;
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .fields-list {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .field-row {
    display: flex;
    flex-direction: column;
    gap: 0.28rem;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .field-row > span {
    font-size: 0.64rem;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .save-btn {
    margin-top: auto;
    width: 100%;
    padding: 0.58rem;
  }

  .grid-pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.8rem 0.85rem;
    box-shadow: var(--shadow-sm);
  }

  .selection-bar {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    font-size: 0.8rem;
    color: var(--text-secondary);
  }

  .table-wrap {
    overflow: auto;
    margin-top: 0.65rem;
    flex: 1;
    min-height: 0;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.83rem;
  }

  thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    background: rgba(36, 32, 26, 0.94);
    backdrop-filter: blur(8px);
    text-transform: uppercase;
    font-size: 0.63rem;
    font-weight: 700;
    letter-spacing: 0.09em;
    color: var(--text-muted);
  }

  th,
  td {
    text-align: left;
    padding: 0.5rem 0.55rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  tbody tr {
    transition: background 0.12s ease;
  }

  tbody tr:hover {
    background: rgba(36, 32, 26, 0.5);
  }

  tbody tr:last-child td {
    border-bottom: 0;
  }

  tr.selected {
    background: var(--accent-soft);
    box-shadow: inset 2px 0 0 var(--accent);
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 0.76rem;
  }

  .empty {
    color: var(--text-secondary);
    padding: 1.5rem;
    text-align: center;
  }
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(8, 6, 4, 0.72);
    backdrop-filter: blur(6px);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 50;
    animation: modal-fade 0.16s ease;
  }

  @keyframes modal-fade {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  .modal {
    background: linear-gradient(180deg, #211c16 0%, var(--bg-surface) 30%);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    width: min(760px, 92vw);
    max-height: 84vh;
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    padding: 1.15rem 1.2rem;
    box-shadow: var(--shadow-lg);
    animation: modal-pop 0.18s ease;
  }

  @keyframes modal-pop {
    from {
      transform: translateY(10px) scale(0.99);
      opacity: 0;
    }
    to {
      transform: translateY(0) scale(1);
      opacity: 1;
    }
  }

  .modal-header,
  .modal-footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.65rem;
    flex-wrap: wrap;
  }

  .modal-header h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 1.16rem;
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .ext-table-wrap {
    overflow: auto;
    max-height: 48vh;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  .add-ext-row {
    display: flex;
    gap: 0.5rem;
  }

  .add-ext-row input {
    flex: 1;
    min-width: 0;
  }

  .panel-actions {
    display: flex;
    gap: 0.35rem;
    flex-wrap: wrap;
    align-items: center;
  }

  .modal-wide {
    width: min(940px, 95vw);
  }

  .mode-tabs {
    display: inline-flex;
    align-self: flex-start;
    padding: 3px;
    gap: 2px;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: 999px;
    flex-wrap: wrap;
  }

  .mode-tabs button {
    background: transparent;
    border: 0;
    color: var(--text-secondary);
    padding: 0.34rem 0.8rem;
    border-radius: 999px;
    font-size: 0.75rem;
    font-weight: 600;
  }

  .mode-tabs button:hover:not(:disabled) {
    background: transparent;
    color: var(--text-primary);
  }

  .mode-tabs button.primary {
    background: var(--accent);
    color: var(--accent-contrast);
  }

  .mode-tabs button.primary:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  .chip {
    font-size: 0.74rem;
    padding: 0.3rem 0.62rem;
  }

  .error-line {
    color: var(--danger);
    font-size: 0.8rem;
    background: var(--danger-soft);
    border: 1px solid rgba(217, 139, 122, 0.28);
    border-radius: var(--radius-sm);
    padding: 0.5rem 0.7rem;
  }

  .cover-box {
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 0.55rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    background: var(--bg-inset);
  }

  .cover-thumb {
    width: 100%;
    max-height: 150px;
    object-fit: contain;
    border-radius: 6px;
  }

  .cover-meta,
  .cover-empty {
    font-size: 0.72rem;
    color: var(--text-muted);
    text-align: center;
  }

  .cover-controls {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .cover-btns {
    display: flex;
    gap: 0.35rem;
    flex-wrap: wrap;
  }

  .autonum-grid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 0.55rem;
    align-items: end;
  }

  .filter-strategy {
    background: var(--bg-inset);
    color: var(--text-primary);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    padding: 0.42rem 0.55rem;
    font: inherit;
    font-size: 0.8rem;
  }

  .case-btn {
    padding: 0.42rem 0.6rem;
    font-family: var(--font-mono);
    font-size: 0.78rem;
  }

  .case-btn.active-case {
    background: var(--accent-soft);
    color: var(--accent);
    border-color: var(--accent);
  }

  .regex-error {
    color: var(--danger);
  }

</style>
