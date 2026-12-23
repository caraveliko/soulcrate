<script lang="ts">
  import Icon from "./Icon.svelte";
  import { confirmDialog } from "./confirm";
  import {
    SHORTCUT_LABELS,
    THEME_PRESETS,
    settingsStore,
    type ColumnAlign,
    type FieldType,
    type FindStrategy,
  } from "./stores/settings.svelte";

  type SectionId =
    | "appearance"
    | "typography"
    | "layout"
    | "tables"
    | "tagPanel"
    | "tagsAndFiles"
    | "behavior"
    | "library"
    | "network"
    | "shortcuts"
    | "profiles";

  interface SectionMeta {
    id: SectionId;
    label: string;
    icon: string;
    keywords: string;
  }

  const SECTIONS: SectionMeta[] = [
    {
      id: "appearance",
      label: "Apariencia y tema",
      icon: "palette",
      keywords: "tema color paleta oscuro claro acento fondo bordes radio sombra densidad preset",
    },
    {
      id: "typography",
      label: "Tipografía y escala",
      icon: "type",
      keywords: "fuente letra tamaño escala zoom interfaz iconos mono serif sans",
    },
    {
      id: "layout",
      label: "Layout y paneles",
      icon: "layout",
      keywords: "sidebar barra lateral inspector reproductor compacta minimal portada grid menu secciones",
    },
    {
      id: "tables",
      label: "Tablas y columnas",
      icon: "columns",
      keywords: "columnas cuadricula grid zebra ordenar natural expresion formato ancho alineacion",
    },
    {
      id: "tagPanel",
      label: "Panel de etiquetas",
      icon: "tag",
      keywords: "panel campos etiquetas caratula autoguardado autocompletar multilinea",
    },
    {
      id: "tagsAndFiles",
      label: "Etiquetas y archivos",
      icon: "folder",
      keywords: "id3 mp4 flac ceros separador fecha extensiones generos mapeo asignacion",
    },
    {
      id: "behavior",
      label: "Comportamiento y avisos",
      icon: "bell",
      keywords: "confirmar aviso guardar borrar buscar regex filtro automatico",
    },
    {
      id: "library",
      label: "Biblioteca y listas",
      icon: "library",
      keywords: "directorio inicio favorito replaygain m3u m3u8 bom playlist",
    },
    {
      id: "network",
      label: "Red y fuentes",
      icon: "globe",
      keywords: "discogs musicbrainz caratula proxy timeout puerto red",
    },
    {
      id: "shortcuts",
      label: "Atajos de teclado",
      icon: "keyboard",
      keywords: "teclado atajos shortcuts ctrl alt f3 f5 space",
    },
    {
      id: "profiles",
      label: "Perfiles y copia",
      icon: "shield",
      keywords: "perfil exportar importar json backup restaurar defecto",
    },
  ];

  const FONT_SANS_OPTIONS = [
    {
      label: "Inter / Sistema (por defecto)",
      value:
        'Inter, "Avenir Next", "Segoe UI", system-ui, -apple-system, BlinkMacSystemFont, sans-serif',
    },
    {
      label: "Sistema nativo",
      value: "system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif",
    },
    {
      label: "Humanista cálida",
      value: '"Avenir Next", "Trebuchet MS", "Segoe UI", system-ui, sans-serif',
    },
    {
      label: "Geométrica limpia",
      value: '"Century Gothic", "Futura", "Avenir Next", system-ui, sans-serif',
    },
  ];

  const FONT_DISPLAY_OPTIONS = [
    {
      label: "Editorial serif (por defecto)",
      value: '"Iowan Old Style", "Palatino Linotype", Palatino, "Book Antiqua", Georgia, serif',
    },
    { label: "Georgia clásica", value: 'Georgia, "Times New Roman", serif' },
    { label: "Igual que la interfaz (Sans)", value: "var(--font-sans)" },
    { label: "Monoespaciada técnica", value: "var(--font-mono)" },
  ];

  const FONT_MONO_OPTIONS = [
    {
      label: "Sistema mono (por defecto)",
      value: 'ui-monospace, "SF Mono", SFMono-Regular, Menlo, Monaco, Consolas, monospace',
    },
    { label: "JetBrains / Fira Code", value: '"JetBrains Mono", "Fira Code", ui-monospace, monospace' },
    { label: "Consolas / Courier", value: 'Consolas, "Courier New", monospace' },
  ];

  let activeSection = $state<SectionId>("appearance");
  let searchQuery = $state("");
  let statusMessage = $state("");
  let statusTone = $state<"ok" | "error">("ok");

  // New column / field / genre / mapping / profile inputs
  let newColLabel = $state("");
  let newColExpr = $state("");
  let newFieldKey = $state("");
  let newFieldLabel = $state("");
  let newGenre = $state("");
  let newMapSource = $state("");
  let newMapTarget = $state("");
  let newProfileName = $state("");
  let capturingShortcut = $state<string | null>(null);
  let importInputEl = $state<HTMLInputElement | null>(null);

  const s = $derived(settingsStore.value);

  const filteredSections = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return SECTIONS;
    return SECTIONS.filter(
      (sec) => sec.label.toLowerCase().includes(q) || sec.keywords.includes(q),
    );
  });

  function showStatus(msg: string, tone: "ok" | "error" = "ok") {
    statusMessage = msg;
    statusTone = tone;
    setTimeout(() => {
      if (statusMessage === msg) statusMessage = "";
    }, 3500);
  }

  function save() {
    settingsStore.persist();
  }

  function moveItem<T>(arr: T[], index: number, delta: number) {
    const next = index + delta;
    if (next < 0 || next >= arr.length) return;
    const [item] = arr.splice(index, 1);
    arr.splice(next, 0, item);
    save();
  }

  function addColumn() {
    const label = newColLabel.trim();
    const expr = newColExpr.trim();
    if (!label || !expr) return;
    s.tables.columns.push({
      id: `custom_${Date.now()}`,
      label,
      expr,
      visible: true,
      width: 140,
      align: "left",
    });
    newColLabel = "";
    newColExpr = "";
    save();
    showStatus(`Columna «${label}» añadida.`);
  }

  function removeColumn(id: string) {
    s.tables.columns = s.tables.columns.filter((c) => c.id !== id);
    save();
  }

  function addTagField() {
    const key = newFieldKey.trim().toUpperCase();
    const label = newFieldLabel.trim() || key;
    if (!key) return;
    if (s.tagPanel.fields.some((f) => f.key.toUpperCase() === key)) {
      showStatus(`El campo ${key} ya existe en el panel.`, "error");
      return;
    }
    s.tagPanel.fields.push({
      key,
      label,
      type: "text",
      visible: true,
      rows: 1,
      defaultValue: "",
      customValues: [],
    });
    newFieldKey = "";
    newFieldLabel = "";
    save();
    showStatus(`Campo «${label}» añadido.`);
  }

  function removeTagField(key: string) {
    s.tagPanel.fields = s.tagPanel.fields.filter((f) => f.key !== key);
    save();
  }

  function addGenre() {
    const g = newGenre.trim();
    if (!g) return;
    if (!s.tagsAndFiles.customGenres.includes(g)) {
      s.tagsAndFiles.customGenres.push(g);
      save();
    }
    newGenre = "";
  }

  function removeGenre(g: string) {
    s.tagsAndFiles.customGenres = s.tagsAndFiles.customGenres.filter((x) => x !== g);
    save();
  }

  function addMapping() {
    const source = newMapSource.trim();
    const target = newMapTarget.trim();
    if (!source || !target) return;
    s.tagsAndFiles.fieldMappings.push({
      id: `map_${Date.now()}`,
      source,
      target,
    });
    newMapSource = "";
    newMapTarget = "";
    save();
  }

  function removeMapping(id: string) {
    s.tagsAndFiles.fieldMappings = s.tagsAndFiles.fieldMappings.filter((m) => m.id !== id);
    save();
  }

  function formatKeyEvent(e: KeyboardEvent): string | null {
    if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return null;
    const parts: string[] = [];
    if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
    if (e.altKey) parts.push("Alt");
    if (e.shiftKey) parts.push("Shift");
    const key = e.key === " " ? "Space" : e.key.length === 1 ? e.key.toUpperCase() : e.key;
    parts.push(key);
    return parts.join("+");
  }

  function handleShortcutKeydown(e: KeyboardEvent, id: string) {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      capturingShortcut = null;
      return;
    }
    const combo = formatKeyEvent(e);
    if (!combo) return;
    s.shortcuts[id] = combo;
    capturingShortcut = null;
    save();
    showStatus(`Atajo actualizado a ${combo}.`);
  }

  function exportConfigFile() {
    const blob = new Blob([settingsStore.exportJson()], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `soulcrate-config-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
    showStatus("Configuración exportada en JSON.");
  }

  async function handleImportFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    const text = await file.text();
    const res = settingsStore.importJson(text);
    input.value = "";
    if (res.ok) {
      showStatus("Configuración importada correctamente.");
    } else {
      showStatus(res.error ?? "No se pudo importar el archivo.", "error");
    }
  }

  async function confirmResetAll() {
    const ok = await confirmDialog({
      title: "Restablecer toda la configuración",
      message: "Se restaurarán el tema, tipografía, columnas, campos del panel y atajos a los valores por defecto.",
      confirmLabel: "Restablecer",
    });
    if (!ok) return;
    settingsStore.resetAll();
    showStatus("Valores por defecto restaurados.");
  }

  function saveCurrentProfile() {
    const name = newProfileName.trim();
    if (!name) return;
    settingsStore.saveProfile(name);
    newProfileName = "";
    showStatus(`Perfil «${name}» guardado.`);
  }
</script>

<div class="settings-view">
  <header class="view-head settings-head">
    <div>
      <p class="eyebrow">Preferencias · Personalización total</p>
      <h2 class="view-title">Opciones y Apariencia</h2>
      <p class="view-sub">
        Controla el tema, tipografía, paneles, columnas, etiquetas, avisos, atajos y perfiles. Todos los cambios visuales se aplican en vivo.
      </p>
    </div>

    <div class="head-actions">
      <div class="search-box">
        <Icon name="search" size={14} />
        <input
          type="search"
          placeholder="Buscar opción (ej. tema, columnas, id3)..."
          bind:value={searchQuery}
        />
      </div>
      {#if statusMessage}
        <span class="status-pill" class:error={statusTone === "error"}>{statusMessage}</span>
      {/if}
    </div>
  </header>

  <div class="settings-body">
    <nav class="settings-rail" aria-label="Categorías de opciones">
      {#each filteredSections as sec (sec.id)}
        <button
          type="button"
          class="rail-item"
          class:active={activeSection === sec.id}
          onclick={() => (activeSection = sec.id)}
        >
          <Icon name={sec.icon} size={15} />
          <span>{sec.label}</span>
        </button>
      {/each}
      {#if filteredSections.length === 0}
        <p class="rail-empty">Sin coincidencias para «{searchQuery}».</p>
      {/if}
    </nav>

    <section class="settings-panel">
      {#if activeSection === "appearance"}
        <div class="panel-section">
          <h3>Presets de tema</h3>
          <div class="preset-grid">
            {#each THEME_PRESETS as preset (preset.id)}
              <button
                type="button"
                class="preset-card"
                class:active={s.appearance.preset === preset.id}
                onclick={() => {
                  settingsStore.applyPreset(preset.id);
                  showStatus(`Tema «${preset.name}» aplicado.`);
                }}
              >
                <div class="swatches">
                  <span style:background={preset.bgApp}></span>
                  <span style:background={preset.bgSurface}></span>
                  <span style:background={preset.accent}></span>
                  <span style:background={preset.textPrimary}></span>
                </div>
                <strong>{preset.name}</strong>
                <small>{preset.description}</small>
              </button>
            {/each}
          </div>
        </div>

        <div class="panel-section">
          <h3>Ajuste fino de colores</h3>
          <div class="grid-2">
            <label class="field-row">
              <span>Modo de color</span>
              <select
                bind:value={s.appearance.colorMode}
                onchange={() => settingsStore.markCustomAppearance()}
              >
                <option value="dark">Oscuro</option>
                <option value="light">Claro</option>
                <option value="system">Seguir sistema</option>
              </select>
            </label>

            <label class="field-row color-field">
              <span>Color de acento</span>
              <div class="color-pair">
                <input
                  type="color"
                  bind:value={s.appearance.accent}
                  oninput={() => settingsStore.markCustomAppearance()}
                />
                <span class="mono">{s.appearance.accent}</span>
              </div>
            </label>

            <label class="field-row color-field">
              <span>Fondo principal</span>
              <div class="color-pair">
                <input
                  type="color"
                  bind:value={s.appearance.bgApp}
                  oninput={() => settingsStore.markCustomAppearance()}
                />
                <span class="mono">{s.appearance.bgApp}</span>
              </div>
            </label>

            <label class="field-row color-field">
              <span>Superficie de tarjetas</span>
              <div class="color-pair">
                <input
                  type="color"
                  bind:value={s.appearance.bgSurface}
                  oninput={() => settingsStore.markCustomAppearance()}
                />
                <span class="mono">{s.appearance.bgSurface}</span>
              </div>
            </label>

            <label class="field-row color-field">
              <span>Superficie elevada</span>
              <div class="color-pair">
                <input
                  type="color"
                  bind:value={s.appearance.bgElevated}
                  oninput={() => settingsStore.markCustomAppearance()}
                />
                <span class="mono">{s.appearance.bgElevated}</span>
              </div>
            </label>
          </div>
        </div>

        <div class="panel-section">
          <h3>Geometría, densidad y efectos</h3>
          <div class="grid-2">
            <label class="field-row">
              <span>Estilo de bordes / radios</span>
              <select bind:value={s.appearance.radiusStyle} onchange={save}>
                <option value="sharp">Recto (estilo estudio)</option>
                <option value="soft">Suave (por defecto)</option>
                <option value="rounded">Redondeado</option>
              </select>
            </label>

            <label class="field-row">
              <span>Densidad de la interfaz</span>
              <select bind:value={s.appearance.density} onchange={save}>
                <option value="compact">Compacta (más filas visibles)</option>
                <option value="comfortable">Cómoda (por defecto)</option>
                <option value="spacious">Amplia</option>
              </select>
            </label>

            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.appearance.ambientGlow} onchange={save} />
              <span>Brillo ambiental radial en el fondo</span>
            </label>

            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.appearance.shadows} onchange={save} />
              <span>Sombras en tarjetas y paneles</span>
            </label>
          </div>
        </div>

        <div class="panel-section preview-card">
          <div class="preview-head">
            <span class="eyebrow">Vista previa en vivo</span>
            <button type="button" class="btn-secondary">Botón secundario</button>
          </div>
          <h4>SoulCrate — Sala de escucha</h4>
          <p>Texto secundario con acento <span class="accent-chip">activo</span> y métricas <code class="mono">FLAC 24/96 · 1420 kbps</code>.</p>
        </div>

      {:else if activeSection === "typography"}
        <div class="panel-section">
          <h3>Fuentes</h3>
          <div class="stack">
            <label class="field-row">
              <span>Fuente de interfaz</span>
              <select bind:value={s.typography.fontSans} onchange={save}>
                {#each FONT_SANS_OPTIONS as opt (opt.value)}
                  <option value={opt.value}>{opt.label}</option>
                {/each}
              </select>
            </label>
            <label class="field-row">
              <span>Fuente de títulos</span>
              <select bind:value={s.typography.fontDisplay} onchange={save}>
                {#each FONT_DISPLAY_OPTIONS as opt (opt.value)}
                  <option value={opt.value}>{opt.label}</option>
                {/each}
              </select>
            </label>
            <label class="field-row">
              <span>Fuente monoespaciada (códigos, expresiones, tiempos)</span>
              <select bind:value={s.typography.fontMono} onchange={save}>
                {#each FONT_MONO_OPTIONS as opt (opt.value)}
                  <option value={opt.value}>{opt.label}</option>
                {/each}
              </select>
            </label>
          </div>
        </div>

        <div class="panel-section">
          <h3>Tamaño y escalado</h3>
          <div class="stack">
            <label class="slider-row">
              <span>Tamaño de fuente base</span>
              <input type="range" min="12" max="18" step="0.5" bind:value={s.typography.baseFontSize} oninput={save} />
              <strong class="mono">{s.typography.baseFontSize} px</strong>
            </label>
            <label class="slider-row">
              <span>Escalado de interfaz</span>
              <input type="range" min="85" max="125" step="5" bind:value={s.typography.uiScale} oninput={save} />
              <strong class="mono">{s.typography.uiScale}%</strong>
            </label>
            <label class="slider-row">
              <span>Escalado de iconos y barra</span>
              <input type="range" min="85" max="130" step="5" bind:value={s.typography.iconScale} oninput={save} />
              <strong class="mono">{s.typography.iconScale}%</strong>
            </label>
          </div>
        </div>

        <div class="panel-section preview-card">
          <p class="eyebrow">Muestra tipográfica</p>
          <h4 style:font-family={s.typography.fontDisplay}>Miles Davis — Kind of Blue (1959)</h4>
          <p style:font-family={s.typography.fontSans}>
            So What · Freddie Freeloader · Blue in Green · All Blues
          </p>
          <code class="mono" style:font-family={s.typography.fontMono}>
            $num(%track%,2) - %artist% - %title% [%year%]
          </code>
        </div>

      {:else if activeSection === "layout"}
        <div class="panel-section">
          <h3>Barra lateral y navegación</h3>
          <div class="stack">
            <label class="slider-row">
              <span>Ancho de la barra lateral</span>
              <input type="range" min="180" max="300" step="4" bind:value={s.layout.sidebarWidth} oninput={save} />
              <strong class="mono">{s.layout.sidebarWidth} px</strong>
            </label>
          </div>
          <div class="grid-2 mt">
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.showPlaylistsSection} onchange={save} />
              <span>Mostrar sección «Playlists»</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.showToolsSection} onchange={save} />
              <span>Mostrar acordeón «Herramientas»</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.showReviewsNav} onchange={save} />
              <span>Mostrar «Revisión Discogs»</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.showSoulseekNav} onchange={save} />
              <span>Mostrar «Soulseek P2P»</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.showConverterNav} onchange={save} />
              <span>Mostrar «Conversor»</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.showHealthNav} onchange={save} />
              <span>Mostrar «Salud»</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.showNowPlayingArtInSidebar} onchange={save} />
              <span>Mostrar carátula en reproducción en la barra lateral</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.inspectorDefaultOpen} onchange={save} />
              <span>Abrir Inspector automáticamente al iniciar</span>
            </label>
          </div>
        </div>

        <div class="panel-section">
          <h3>Vistas y barra de reproducción</h3>
          <div class="grid-2">
            <label class="field-row">
              <span>Vista inicial de Biblioteca</span>
              <select bind:value={s.layout.defaultLibraryView} onchange={save}>
                <option value="albums">Álbumes</option>
                <option value="grouped">Agrupada</option>
                <option value="tracks">Pistas</option>
                <option value="artists">Artistas</option>
                <option value="genres">Géneros</option>
              </select>
            </label>
            <label class="field-row">
              <span>Tamaño de carátulas en cuadrícula</span>
              <select bind:value={s.layout.coverGridSize} onchange={save}>
                <option value="sm">Pequeño (denso)</option>
                <option value="md">Medio (por defecto)</option>
                <option value="lg">Grande</option>
                <option value="xl">Extra grande</option>
              </select>
            </label>
            <label class="field-row">
              <span>Estilo de barra de reproducción</span>
              <select bind:value={s.layout.playerBarStyle} onchange={save}>
                <option value="full">Completa (76 px)</option>
                <option value="compact">Compacta (66 px)</option>
                <option value="minimal">Minimal (58 px)</option>
              </select>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.layout.titleShowsSection} onchange={save} />
              <span>Mostrar sección actual en el título de la ventana</span>
            </label>
          </div>
        </div>

      {:else if activeSection === "tables"}
        <div class="panel-section">
          <h3>Comportamiento visual de tablas</h3>
          <div class="grid-2">
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tables.gridLines} onchange={save} />
              <span>Mostrar líneas de cuadrícula</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tables.zebraRows} onchange={save} />
              <span>Filas alternas sombreadas (zebra)</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tables.naturalSort} onchange={save} />
              <span>Usar ordenación natural (2 antes que 10)</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tables.jumpOnEdit} onchange={save} />
              <span>Saltar al siguiente archivo tras editar en línea</span>
            </label>
          </div>
        </div>

        <div class="panel-section">
          <div class="section-head">
            <h3>Editor de columnas</h3>
            <button type="button" class="btn-secondary" onclick={() => { settingsStore.resetColumns(); showStatus("Columnas restablecidas."); }}>
              <Icon name="rotate" size={13} />
              <span>Restablecer</span>
            </button>
          </div>
          <div class="list-table">
            {#each s.tables.columns as col, i (col.id)}
              <div class="list-row col-row">
                <input type="checkbox" bind:checked={col.visible} onchange={save} aria-label={`Mostrar ${col.label}`} />
                <input type="text" class="compact-input" bind:value={col.label} onchange={save} placeholder="Etiqueta" />
                <input type="text" class="compact-input mono" bind:value={col.expr} onchange={save} placeholder="%campo%" />
                <input type="number" class="compact-input num" min="40" max="500" bind:value={col.width} onchange={save} title="Ancho (px)" />
                <select
                  class="compact-select"
                  value={col.align}
                  onchange={(e) => { col.align = (e.currentTarget as HTMLSelectElement).value as ColumnAlign; save(); }}
                >
                  <option value="left">Izq</option>
                  <option value="center">Cen</option>
                  <option value="right">Der</option>
                </select>
                <div class="row-actions">
                  <button type="button" class="mini-btn" onclick={() => moveItem(s.tables.columns, i, -1)} disabled={i === 0} title="Subir">
                    <Icon name="arrow-up" size={12} />
                  </button>
                  <button type="button" class="mini-btn" onclick={() => moveItem(s.tables.columns, i, 1)} disabled={i === s.tables.columns.length - 1} title="Bajar">
                    <Icon name="arrow-down" size={12} />
                  </button>
                  <button type="button" class="mini-btn danger" onclick={() => removeColumn(col.id)} title="Eliminar">
                    <Icon name="trash" size={12} />
                  </button>
                </div>
              </div>
            {/each}
          </div>

          <div class="inline-add">
            <input type="text" placeholder="Nombre de columna" bind:value={newColLabel} />
            <input type="text" class="mono" placeholder="Expresión (ej. %composer%)" bind:value={newColExpr} />
            <button type="button" onclick={addColumn}>
              <Icon name="plus" size={14} />
              <span>Añadir</span>
            </button>
          </div>
        </div>

      {:else if activeSection === "tagPanel"}
        <div class="panel-section">
          <h3>Opciones del Panel de etiquetas</h3>
          <div class="grid-2">
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagPanel.showCover} onchange={save} />
              <span>Mostrar vista previa de carátula</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagPanel.showFolderBar} onchange={save} />
              <span>Mostrar selector de directorio</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagPanel.autosaveOnSwitch} onchange={save} />
              <span>Guardar etiquetas al cambiar de selección</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagPanel.autocomplete} onchange={save} />
              <span>Autocompletar en cuadros de selección</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagPanel.preferExistingValues} onchange={save} />
              <span>Preferir valores existentes en la selección actual</span>
            </label>
          </div>
        </div>

        <div class="panel-section">
          <div class="section-head">
            <h3>Campos configurables</h3>
            <button type="button" class="btn-secondary" onclick={() => { settingsStore.resetTagFields(); showStatus("Campos restablecidos."); }}>
              <Icon name="rotate" size={13} />
              <span>Restablecer</span>
            </button>
          </div>
          <div class="list-table">
            {#each s.tagPanel.fields as field, i (field.key)}
              <div class="list-row field-edit-row">
                <input type="checkbox" bind:checked={field.visible} onchange={save} />
                <span class="mono key-badge">{field.key}</span>
                <input type="text" class="compact-input" bind:value={field.label} onchange={save} />
                <select
                  class="compact-select"
                  value={field.type}
                  onchange={(e) => { field.type = (e.currentTarget as HTMLSelectElement).value as FieldType; save(); }}
                >
                  <option value="text">Texto</option>
                  <option value="multiline">Multilínea</option>
                  <option value="select">Lista</option>
                </select>
                <div class="row-actions">
                  <button type="button" class="mini-btn" onclick={() => moveItem(s.tagPanel.fields, i, -1)} disabled={i === 0} title="Subir">
                    <Icon name="arrow-up" size={12} />
                  </button>
                  <button type="button" class="mini-btn" onclick={() => moveItem(s.tagPanel.fields, i, 1)} disabled={i === s.tagPanel.fields.length - 1} title="Bajar">
                    <Icon name="arrow-down" size={12} />
                  </button>
                  <button type="button" class="mini-btn danger" onclick={() => removeTagField(field.key)} title="Eliminar">
                    <Icon name="trash" size={12} />
                  </button>
                </div>
              </div>
            {/each}
          </div>
          <div class="inline-add">
            <input type="text" class="mono" placeholder="CLAVE (ej. MOOD)" bind:value={newFieldKey} />
            <input type="text" placeholder="Etiqueta visible" bind:value={newFieldLabel} />
            <button type="button" onclick={addTagField}>
              <Icon name="plus" size={14} />
              <span>Añadir campo</span>
            </button>
          </div>
        </div>

      {:else if activeSection === "tagsAndFiles"}
        <div class="panel-section">
          <h3>Políticas de lectura y escritura</h3>
          <p class="hint">Estas preferencias quedan guardadas para sincronizarse con el backend Rust (Fase 2).</p>
          <div class="grid-2">
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagsAndFiles.leadingZerosTrack} onchange={save} />
              <span>Insertar ceros a la izquierda en pistas (01, 02…)</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagsAndFiles.leadingZerosDisc} onchange={save} />
              <span>Insertar ceros a la izquierda en discos</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagsAndFiles.preserveFileTime} onchange={save} />
              <span>Preservar fecha y hora de modificación al guardar</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagsAndFiles.hideFirstFolderImageAsCover} onchange={save} />
              <span>No mostrar la primera imagen del directorio como carátula</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagsAndFiles.id3WriteV2} onchange={save} />
              <span>Escribir etiquetas ID3v2</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagsAndFiles.id3WriteV1} onchange={save} />
              <span>Escribir etiquetas ID3v1</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.tagsAndFiles.mp4ReuseUnmodifiedAtoms} onchange={save} />
              <span>Reutilizar átomos MP4 sin modificar</span>
            </label>
            <label class="field-row">
              <span>Idioma comentarios ID3v2 (ISO-639-2)</span>
              <input type="text" class="mono" maxlength="3" bind:value={s.tagsAndFiles.id3Language} onchange={save} />
            </label>
            <label class="field-row">
              <span>Reemplazar separador de carpetas por</span>
              <input type="text" class="mono" maxlength="4" bind:value={s.tagsAndFiles.folderSeparatorReplacement} onchange={save} />
            </label>
            <label class="field-row">
              <span>Nombre predeterminado de carátulas</span>
              <input type="text" class="mono" bind:value={s.tagsAndFiles.defaultCoverFilename} onchange={save} />
            </label>
          </div>
          <label class="field-row mt">
            <span>Restringir archivos entrantes (extensiones)</span>
            <input type="text" class="mono" bind:value={s.tagsAndFiles.fileFilterExtensions} onchange={save} />
          </label>
        </div>

        <div class="panel-section">
          <h3>Géneros personalizados</h3>
          <label class="toggle-row">
            <input type="checkbox" bind:checked={s.tagsAndFiles.hideStandardGenres} onchange={save} />
            <span>Mostrar solo géneros definidos por el usuario</span>
          </label>
          <div class="chip-list mt">
            {#each s.tagsAndFiles.customGenres as g (g)}
              <span class="chip">
                {g}
                <button type="button" onclick={() => removeGenre(g)} aria-label={`Quitar ${g}`}>×</button>
              </span>
            {/each}
            {#if s.tagsAndFiles.customGenres.length === 0}
              <span class="hint">Aún no has añadido géneros propios.</span>
            {/if}
          </div>
          <div class="inline-add">
            <input type="text" placeholder="Añadir género (ej. Post-Punk, Ambient)" bind:value={newGenre} />
            <button type="button" onclick={addGenre}>Añadir</button>
          </div>
        </div>

        <div class="panel-section">
          <h3>Asignación / mapeo de campos</h3>
          <div class="list-table">
            {#each s.tagsAndFiles.fieldMappings as m (m.id)}
              <div class="list-row map-row">
                <span class="mono">{m.source}</span>
                <span>→</span>
                <span class="mono">{m.target}</span>
                <button type="button" class="mini-btn danger" onclick={() => removeMapping(m.id)}>
                  <Icon name="trash" size={12} />
                </button>
              </div>
            {/each}
            {#if s.tagsAndFiles.fieldMappings.length === 0}
              <p class="hint">Sin mapeos definidos.</p>
            {/if}
          </div>
          <div class="inline-add">
            <input type="text" class="mono" placeholder="Fuente (ej. ORIGINALYEAR)" bind:value={newMapSource} />
            <input type="text" class="mono" placeholder="Destino (ej. ORIGYEAR)" bind:value={newMapTarget} />
            <button type="button" onclick={addMapping}>Añadir</button>
          </div>
        </div>

      {:else if activeSection === "behavior"}
        <div class="panel-section">
          <h3>Búsqueda y filtrado</h3>
          <div class="grid-2">
            <label class="field-row">
              <span>Estrategia de búsqueda predeterminada</span>
              <select
                value={s.behavior.defaultFindStrategy}
                onchange={(e) => { s.behavior.defaultFindStrategy = (e.currentTarget as HTMLSelectElement).value as FindStrategy; save(); }}
              >
                <option value="contains">Contiene</option>
                <option value="begins_with">Empieza con</option>
                <option value="ends_with">Termina con</option>
                <option value="matches_content">Coincide con el contenido</option>
                <option value="matches_word">Coincide con la palabra</option>
                <option value="regex">Expresión regular (Regex)</option>
              </select>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.findCaseSensitive} onchange={save} />
              <span>Distinguir mayúsculas y minúsculas</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.autoApplyFilter} onchange={save} />
              <span>Aplicar filtro automáticamente al escribir</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.keepMovedFilesInList} onchange={save} />
              <span>Mantener archivos movidos en la lista</span>
            </label>
          </div>
        </div>

        <div class="panel-section">
          <h3>Mensajes y confirmaciones</h3>
          <div class="grid-2">
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.confirmOnSave} onchange={save} />
              <span>Confirmar después de guardar etiquetas</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.confirmOnDeleteFile} onchange={save} />
              <span>Confirmar al eliminar archivos</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.confirmOnRemoveTags} onchange={save} />
              <span>Confirmar al suprimir etiquetas</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.confirmOnActionWarning} onchange={save} />
              <span>Mostrar avisos de Acciones en lote</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.confirmOnImportCover} onchange={save} />
              <span>Confirmar al importar carátulas</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.confirmOnUnsavedChanges} onchange={save} />
              <span>Avisar si hay cambios sin guardar</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.behavior.notifyOnExport} onchange={save} />
              <span>Notificar al completar exportación</span>
            </label>
          </div>
        </div>

      {:else if activeSection === "library"}
        <div class="panel-section">
          <h3>Directorios y arranque</h3>
          <div class="stack">
            <label class="field-row">
              <span>Directorio de inicio</span>
              <select bind:value={s.library.startupDirectoryMode} onchange={save}>
                <option value="empty">Vacío</option>
                <option value="previous">Último abierto</option>
                <option value="favorite">Directorio favorito</option>
              </select>
            </label>
            <label class="field-row">
              <span>Directorio favorito</span>
              <input type="text" class="mono" placeholder="/home/usuario/Music" bind:value={s.library.favoriteDirectory} onchange={save} />
            </label>
            <label class="field-row">
              <span>Directorio de carátulas</span>
              <input type="text" class="mono" placeholder="Por defecto (junto al álbum)" bind:value={s.library.coverDirectory} onchange={save} />
            </label>
            <label class="field-row">
              <span>ReplayGain predeterminado</span>
              <select bind:value={s.library.defaultReplayGain} onchange={save}>
                <option value="off">Desactivado</option>
                <option value="track">Por pista</option>
                <option value="album">Por álbum</option>
              </select>
            </label>
          </div>
        </div>

        <div class="panel-section">
          <h3>Exportación de listas de reproducción</h3>
          <div class="grid-2">
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.library.playlistExtendedM3u} onchange={save} />
              <span>Escribir información extendida (#EXTINF)</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.library.playlistRelativePaths} onchange={save} />
              <span>Rutas relativas al directorio de trabajo</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.library.playlistWriteUtf8Bom} onchange={save} />
              <span>Escribir UTF-8 BOM en listas .m3u8</span>
            </label>
            <label class="toggle-row">
              <input type="checkbox" bind:checked={s.library.playlistConfirmDialog} onchange={save} />
              <span>Mostrar diálogo de confirmación de nombre</span>
            </label>
          </div>
        </div>

      {:else if activeSection === "network"}
        <div class="panel-section">
          <h3>Fuentes de metadatos y carátulas</h3>
          <div class="grid-2">
            <label class="field-row">
              <span>Tamaño carátula Discogs</span>
              <select bind:value={s.network.discogsCoverSize} onchange={save}>
                <option value="small">Pequeña</option>
                <option value="medium">Media</option>
                <option value="large">Alta (recomendada)</option>
              </select>
            </label>
            <label class="field-row">
              <span>Tamaño carátula MusicBrainz</span>
              <select bind:value={s.network.musicbrainzCoverSize} onchange={save}>
                <option value="250">250 px</option>
                <option value="500">500 px</option>
                <option value="1200">1200 px</option>
                <option value="original">Original</option>
              </select>
            </label>
            <label class="field-row">
              <span>Tiempo de espera (segundos)</span>
              <input type="number" min="3" max="120" bind:value={s.network.requestTimeoutSec} onchange={save} />
            </label>
          </div>
        </div>

        <div class="panel-section">
          <h3>Proxy</h3>
          <label class="toggle-row">
            <input type="checkbox" bind:checked={s.network.useProxy} onchange={save} />
            <span>Usar servidor proxy</span>
          </label>
          {#if s.network.useProxy}
            <div class="grid-2 mt">
              <label class="field-row">
                <span>Servidor</span>
                <input type="text" class="mono" placeholder="127.0.0.1" bind:value={s.network.proxyHost} onchange={save} />
              </label>
              <label class="field-row">
                <span>Puerto</span>
                <input type="number" min="1" max="65535" bind:value={s.network.proxyPort} onchange={save} />
              </label>
            </div>
          {/if}
        </div>

      {:else if activeSection === "shortcuts"}
        <div class="panel-section">
          <div class="section-head">
            <h3>Atajos de teclado</h3>
            <button type="button" class="btn-secondary" onclick={() => { settingsStore.resetShortcuts(); showStatus("Atajos restablecidos."); }}>
              <Icon name="rotate" size={13} />
              <span>Restablecer</span>
            </button>
          </div>
          <p class="hint">Pulsa un atajo para capturar una nueva combinación. Pulsa Esc para cancelar.</p>
          <div class="list-table">
            {#each Object.keys(SHORTCUT_LABELS) as id (id)}
              <div class="list-row shortcut-row">
                <span>{SHORTCUT_LABELS[id]}</span>
                {#if capturingShortcut === id}
                  <button
                    type="button"
                    class="key-capture"
                    onkeydown={(e) => handleShortcutKeydown(e, id)}
                    onblur={() => (capturingShortcut = null)}
                  >
                    Pulsa una tecla...
                  </button>
                {:else}
                  <button
                    type="button"
                    class="key-btn mono"
                    onclick={() => (capturingShortcut = id)}
                  >
                    {s.shortcuts[id] ?? "Sin asignar"}
                  </button>
                {/if}
              </div>
            {/each}
          </div>
        </div>

      {:else if activeSection === "profiles"}
        <div class="panel-section">
          <h3>Perfiles guardados</h3>
          <p class="hint">Guarda instantáneas de tu configuración (ej. «Modo DJ», «Auditoría de tags», «Claro minimalista»).</p>
          <div class="inline-add">
            <input type="text" placeholder="Nombre del perfil..." bind:value={newProfileName} />
            <button type="button" onclick={saveCurrentProfile}>
              <Icon name="plus" size={14} />
              <span>Guardar actual</span>
            </button>
          </div>
          <div class="list-table mt">
            {#each settingsStore.profiles as prof (prof.id)}
              <div class="list-row profile-row">
                <div>
                  <strong>{prof.name}</strong>
                  <small class="hint block">{new Date(prof.createdAt).toLocaleString("es-ES")}</small>
                </div>
                <div class="row-actions">
                  <button type="button" class="btn-secondary" onclick={() => { settingsStore.loadProfile(prof.id); showStatus(`Perfil «${prof.name}» cargado.`); }}>
                    Aplicar
                  </button>
                  <button type="button" class="mini-btn danger" onclick={() => settingsStore.deleteProfile(prof.id)} title="Eliminar">
                    <Icon name="trash" size={13} />
                  </button>
                </div>
              </div>
            {/each}
            {#if settingsStore.profiles.length === 0}
              <p class="hint">Aún no has guardado ningún perfil.</p>
            {/if}
          </div>
        </div>

        <div class="panel-section">
          <h3>Exportar, importar y restablecer</h3>
          <div class="btn-row">
            <button type="button" onclick={exportConfigFile}>
              <Icon name="download" size={14} />
              <span>Exportar configuración (JSON)</span>
            </button>
            <button type="button" class="btn-secondary" onclick={() => importInputEl?.click()}>
              <Icon name="upload" size={14} />
              <span>Importar JSON</span>
            </button>
            <input
              bind:this={importInputEl}
              type="file"
              accept="application/json,.json"
              class="sr-only"
              onchange={handleImportFile}
            />
            <button type="button" class="btn-danger" onclick={confirmResetAll}>
              <Icon name="rotate" size={14} />
              <span>Restablecer todo</span>
            </button>
          </div>
        </div>
      {/if}
    </section>
  </div>
</div>

<style>
  .settings-view {
    display: flex;
    flex-direction: column;
    gap: 1.15rem;
    height: 100%;
    min-height: 0;
  }

  .settings-head {
    align-items: flex-end;
  }

  .head-actions {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .search-box {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 0.35rem 0.65rem;
    color: var(--text-muted);
    min-width: 260px;
  }

  .search-box input {
    background: transparent;
    border: none;
    outline: none;
    color: var(--text-primary);
    font: inherit;
    font-size: 0.82rem;
    width: 100%;
  }

  .status-pill {
    font-size: 0.78rem;
    padding: 0.3rem 0.65rem;
    border-radius: 999px;
    background: var(--ok-soft);
    color: var(--ok);
    border: 1px solid var(--ok);
  }

  .status-pill.error {
    background: var(--danger-soft);
    color: var(--danger);
    border-color: var(--danger);
  }

  .settings-body {
    display: grid;
    grid-template-columns: 230px minmax(0, 1fr);
    gap: 1.15rem;
    flex: 1;
    min-height: 0;
  }

  .settings-rail {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.55rem;
    overflow-y: auto;
  }

  .rail-item {
    justify-content: flex-start;
    background: transparent;
    color: var(--text-secondary);
    border: 1px solid transparent;
    padding: var(--density-pad);
    font-weight: 500;
    font-size: 0.82rem;
  }

  .rail-item:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .rail-item.active {
    background: var(--accent-soft);
    color: var(--accent);
    border-color: var(--accent);
    font-weight: 600;
  }

  .rail-empty {
    font-size: 0.8rem;
    color: var(--text-muted);
    padding: 0.6rem;
    margin: 0;
  }

  .settings-panel {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 1.25rem 1.4rem;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 1.4rem;
    box-shadow: var(--shadow-sm);
  }

  .panel-section {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding-bottom: 1.2rem;
    border-bottom: 1px solid var(--border-subtle);
  }

  .panel-section:last-child {
    border-bottom: none;
    padding-bottom: 0;
  }

  .panel-section h3 {
    margin: 0;
    font-size: 0.92rem;
    font-weight: 600;
    color: var(--text-primary);
    letter-spacing: 0.01em;
  }

  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .preset-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(175px, 1fr));
    gap: 0.7rem;
  }

  .preset-card {
    flex-direction: column;
    align-items: flex-start;
    text-align: left;
    gap: 0.35rem;
    background: var(--bg-elevated);
    color: var(--text-primary);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 0.8rem;
    box-shadow: var(--shadow-sm);
  }

  .preset-card:hover:not(:disabled) {
    background: var(--bg-hover);
    border-color: var(--border-strong);
  }

  .preset-card.active {
    border-color: var(--accent);
    box-shadow: var(--ring);
  }

  .preset-card small {
    font-size: 0.72rem;
    color: var(--text-muted);
    font-weight: 400;
    line-height: 1.3;
  }

  .swatches {
    display: flex;
    gap: 0.3rem;
    margin-bottom: 0.2rem;
  }

  .swatches span {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 1px solid rgba(128, 128, 128, 0.35);
  }

  .grid-2 {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: 0.75rem 1.15rem;
  }

  .stack {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .field-row,
  .slider-row {
    display: flex;
    flex-direction: column;
    gap: 0.32rem;
    font-size: 0.82rem;
    color: var(--text-secondary);
  }

  .slider-row {
    display: grid;
    grid-template-columns: 190px 1fr 64px;
    align-items: center;
    gap: 0.75rem;
  }

  .field-row input[type="text"],
  .field-row input[type="number"],
  .field-row select,
  .compact-input,
  .compact-select,
  .inline-add input {
    background: var(--bg-inset);
    color: var(--text-primary);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    padding: 0.42rem 0.6rem;
    font: inherit;
    font-size: 0.82rem;
  }

  .color-pair {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    background: var(--bg-inset);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    padding: 0.22rem 0.55rem;
  }

  .color-pair input[type="color"] {
    width: 28px;
    height: 24px;
    border: none;
    background: transparent;
    padding: 0;
    cursor: pointer;
  }

  .toggle-row {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    font-size: 0.82rem;
    color: var(--text-primary);
    cursor: pointer;
  }

  .toggle-row input[type="checkbox"] {
    accent-color: var(--accent);
    width: 15px;
    height: 15px;
  }

  .preview-card {
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    padding: 1rem 1.15rem;
    box-shadow: var(--shadow-md);
  }

  .preview-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  .preview-card h4 {
    margin: 0.25rem 0;
    font-family: var(--font-display);
    font-size: 1.25rem;
    color: var(--text-primary);
  }

  .preview-card p {
    margin: 0;
    color: var(--text-secondary);
    font-size: 0.85rem;
  }

  .accent-chip {
    background: var(--accent-soft);
    color: var(--accent);
    padding: 0.1rem 0.45rem;
    border-radius: 999px;
    font-weight: 600;
  }

  .list-table {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .list-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.4rem 0.55rem;
    border-radius: var(--radius-sm);
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
  }

  .col-row {
    display: grid;
    grid-template-columns: 22px 1fr 1.2fr 70px 66px auto;
  }

  .field-edit-row {
    display: grid;
    grid-template-columns: 22px 130px 1fr 105px auto;
  }

  .map-row {
    justify-content: space-between;
  }

  .shortcut-row,
  .profile-row {
    justify-content: space-between;
  }

  .key-badge {
    font-size: 0.72rem;
    color: var(--accent);
    background: var(--accent-soft);
    padding: 0.18rem 0.45rem;
    border-radius: 4px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-actions {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }

  .mini-btn {
    padding: 0.28rem 0.4rem;
    background: var(--bg-surface);
    color: var(--text-secondary);
    border: 1px solid var(--border-subtle);
  }

  .mini-btn.danger:hover:not(:disabled) {
    color: var(--danger);
    border-color: var(--danger);
    background: var(--danger-soft);
  }

  .btn-secondary {
    background: var(--bg-elevated);
    color: var(--text-primary);
    border: 1px solid var(--border-strong);
  }

  .btn-secondary:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .btn-danger {
    background: var(--danger-soft);
    color: var(--danger);
    border: 1px solid var(--danger);
  }

  .btn-danger:hover:not(:disabled) {
    background: var(--danger);
    color: #fff;
  }

  .btn-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.65rem;
  }

  .inline-add {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 0.4rem;
  }

  .inline-add input {
    flex: 1;
    min-width: 150px;
  }

  .chip-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    padding: 0.2rem 0.55rem;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 0.78rem;
  }

  .chip button {
    background: transparent;
    color: inherit;
    border: none;
    padding: 0;
    font-size: 0.9rem;
    line-height: 1;
  }

  .key-btn,
  .key-capture {
    background: var(--bg-inset);
    color: var(--text-primary);
    border: 1px solid var(--border-strong);
    padding: 0.3rem 0.65rem;
    font-size: 0.78rem;
    min-width: 112px;
  }

  .key-capture {
    border-color: var(--accent);
    color: var(--accent);
    box-shadow: var(--ring);
  }

  .hint {
    margin: 0;
    font-size: 0.78rem;
    color: var(--text-muted);
  }

  .block {
    display: block;
  }

  .mt {
    margin-top: 0.45rem;
  }

  .mono {
    font-family: var(--font-mono);
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
  }

  @media (max-width: 900px) {
    .settings-body {
      grid-template-columns: 1fr;
    }
    .slider-row {
      grid-template-columns: 1fr;
    }
    .col-row,
    .field-edit-row {
      grid-template-columns: 22px 1fr 1fr auto;
    }
  }
</style>
