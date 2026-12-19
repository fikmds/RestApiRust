<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { apiFetch, errorMessage, isSuccessStatus, NetworkError, parseJson } from './lib/api';
  import DownloaderStudio from './lib/components/DownloaderStudio.svelte';
  import EndpointExplorer from './lib/components/EndpointExplorer.svelte';
  import FactsStudio from './lib/components/FactsStudio.svelte';
  import HealthStrip from './lib/components/HealthStrip.svelte';
  import ItemsPanel from './lib/components/ItemsPanel.svelte';
  import SearchStudio from './lib/components/SearchStudio.svelte';
  import ToolsStudio from './lib/components/ToolsStudio.svelte';
  import type { CatalogData, EndpointMeta, Envelope, StudioTab } from './lib/types';

  type CatalogState = 'loading' | 'ready' | 'error';
  type Theme = 'light' | 'dark';

  const TABS: { id: StudioTab; label: string; icon: string; hint: string }[] = [
    { id: 'downloader', label: 'Downloader', icon: '↓', hint: 'TikTok, YouTube, ekstrak & periksa URL' },
    { id: 'search', label: 'Search', icon: '⌕', hint: 'Wikipedia, GitHub, crates, musik, buku, kamus' },
    { id: 'facts', label: 'Fakta', icon: '✦', hint: 'Fakta unik, sejarah hari ini, kutipan' },
    { id: 'tools', label: 'Tools', icon: '⚙', hint: 'QR, hash, encode, generator, teks, waktu' },
    { id: 'items', label: 'Items', icon: '▤', hint: 'Kelola item dengan filter dan urutan' },
    { id: 'explorer', label: 'API Explorer', icon: '{ }', hint: 'Coba semua endpoint dan lihat respons' },
  ];

  let endpoints = $state<EndpointMeta[]>([]);
  let catalogState = $state<CatalogState>('loading');
  let catalogError = $state('');
  let itemsRefresh = $state(0);
  let activeTab = $state<StudioTab>('downloader');
  let visited = $state<Record<StudioTab, boolean>>({
    downloader: true,
    search: false,
    facts: false,
    tools: false,
    items: false,
    explorer: false,
  });
  const scrollByTab: Partial<Record<StudioTab, number>> = {};

  function initialTheme(): Theme {
    const saved = document.documentElement.dataset.theme;
    if (saved === 'dark' || saved === 'light') return saved;
    return window.matchMedia('(prefers-color-scheme: dark)').matches
      ? 'dark'
      : 'light';
  }

  let theme = $state<Theme>('light');

  function setTheme(next: Theme) {
    theme = next;
    document.documentElement.dataset.theme = next;
    try {
      window.localStorage.setItem('restapirust-theme', next);
    } catch {
      // Pilihan tema tetap berlaku untuk sesi ini.
    }
  }

  async function activateTab(
    id: StudioTab,
    historyMode: 'push' | 'none' = 'push',
  ) {
    if (id === activeTab) return;
    scrollByTab[activeTab] = window.scrollY;
    activeTab = id;
    visited[id] = true;
    if (historyMode === 'push') {
      try {
        window.history.pushState(null, '', `#${id}`);
      } catch {
        // Hash URL opsional; abaikan bila history tidak tersedia.
      }
    }
    await tick();
    window.scrollTo({ top: scrollByTab[id] ?? 0, behavior: 'instant' });
  }

  function selectTab(id: StudioTab) {
    void activateTab(id);
  }

  function onTabKeydown(event: KeyboardEvent, index: number) {
    let nextIndex: number | null = null;
    if (event.key === 'ArrowRight') nextIndex = (index + 1) % TABS.length;
    else if (event.key === 'ArrowLeft') {
      nextIndex = (index - 1 + TABS.length) % TABS.length;
    } else if (event.key === 'Home') nextIndex = 0;
    else if (event.key === 'End') nextIndex = TABS.length - 1;
    if (nextIndex === null) return;
    event.preventDefault();
    const nextTab = TABS[nextIndex];
    if (!nextTab) return;
    void activateTab(nextTab.id);
    void tick().then(() => {
      document.getElementById(`tab-${nextTab.id}`)?.focus();
    });
  }

  function tabFromHash(): StudioTab | null {
    const raw = window.location.hash.replace(/^#/, '');
    return TABS.some((tab) => tab.id === raw) ? (raw as StudioTab) : null;
  }

  function syncFromHash() {
    const next = tabFromHash();
    if (next && next !== activeTab) void activateTab(next, 'none');
  }

  async function loadCatalog() {
    catalogState = 'loading';
    catalogError = '';
    try {
      const response = await apiFetch('/api/endpoints');
      if (!isSuccessStatus(response.status)) {
        catalogState = 'error';
        catalogError = errorMessage(response);
        return;
      }
      const envelope = parseJson(response.bodyText) as Envelope<CatalogData> | null;
      if (!envelope?.data || !Array.isArray(envelope.data.endpoints)) {
        catalogState = 'error';
        catalogError = 'Respons katalog tidak berbentuk envelope yang dikenal.';
        return;
      }
      endpoints = envelope.data.endpoints;
      catalogState = 'ready';
    } catch (error) {
      catalogState = 'error';
      catalogError =
        error instanceof NetworkError
          ? error.message
          : 'Katalog endpoint gagal dimuat.';
    }
  }

  onMount(() => {
    theme = initialTheme();
    const fromHash = tabFromHash();
    if (fromHash) {
      activeTab = fromHash;
      visited[fromHash] = true;
    }
    void loadCatalog();
    window.addEventListener('hashchange', syncFromHash);
    window.addEventListener('popstate', syncFromHash);
    return () => {
      window.removeEventListener('hashchange', syncFromHash);
      window.removeEventListener('popstate', syncFromHash);
    };
  });

  let pluginCount = $derived(new Set(endpoints.map((e) => e.plugin)).size);
  let categoryCount = $derived(new Set(endpoints.map((e) => e.category)).size);
</script>

<a class="skip-link" href="#konten">Lewati ke konten</a>

<header class="site-header">
  <div class="shell header-inner">
    <div class="brand">
      <span class="brand-mark" aria-hidden="true">R</span>
      <div>
        <p class="brand-name">RestApiRust</p>
        <p class="brand-sub">REST API dan studio dalam satu tempat</p>
      </div>
    </div>
    <div class="theme-toggle" role="group" aria-label="Tema tampilan">
      <button
        type="button"
        aria-pressed={theme === 'light'}
        class:active={theme === 'light'}
        onclick={() => setTheme('light')}
      >
        Terang
      </button>
      <button
        type="button"
        aria-pressed={theme === 'dark'}
        class:active={theme === 'dark'}
        onclick={() => setTheme('dark')}
      >
        Gelap
      </button>
    </div>
  </div>
</header>

<main id="konten" class="shell main">
  <section class="hero" aria-labelledby="hero-title">
    <div class="hero-copy">
      <h1 id="hero-title">
        Satu tempat untuk mencoba downloader, pencarian, fakta, tools, dan pengelolaan item dari API ini.
      </h1>
    </div>
    <dl class="hero-stats">
      <div>
        <dt>Endpoint</dt>
        <dd>{catalogState === 'ready' ? endpoints.length : '…'}</dd>
      </div>
      <div>
        <dt>Plugin</dt>
        <dd>{catalogState === 'ready' ? pluginCount : '…'}</dd>
      </div>
      <div>
        <dt>Kategori</dt>
        <dd>{catalogState === 'ready' ? categoryCount : '…'}</dd>
      </div>
    </dl>
  </section>

  <HealthStrip
    endpointCount={catalogState === 'ready' ? endpoints.length : null}
    pluginCount={catalogState === 'ready' ? pluginCount : null}
    {catalogState}
  />

  <div class="studio-tabs" role="tablist" aria-label="Menu studio">
    {#each TABS as tab, index (tab.id)}
      <button
        type="button"
        role="tab"
        id={`tab-${tab.id}`}
        aria-selected={activeTab === tab.id}
        aria-controls={`panel-${tab.id}`}
        tabindex={activeTab === tab.id ? 0 : -1}
        class="studio-tab"
        class:active={activeTab === tab.id}
        onclick={() => selectTab(tab.id)}
        onkeydown={(event) => onTabKeydown(event, index)}
      >
        <span class="tab-icon mono" aria-hidden="true">{tab.icon}</span>
        <span class="tab-text">
          <span class="tab-label">{tab.label}</span>
          <span class="tab-hint">{tab.hint}</span>
        </span>
      </button>
    {/each}
  </div>

  {#each TABS as tab (tab.id)}
    <div
      id={`panel-${tab.id}`}
      class="tab-panel"
      class:panel={tab.id === 'downloader' ||
        tab.id === 'search' ||
        tab.id === 'facts' ||
        tab.id === 'tools'}
      role="tabpanel"
      aria-labelledby={`tab-${tab.id}`}
      hidden={activeTab !== tab.id}
      inert={activeTab !== tab.id}
    >
      {#if visited[tab.id]}
        {#if tab.id === 'downloader'}
          <DownloaderStudio />
        {:else if tab.id === 'search'}
          <SearchStudio />
        {:else if tab.id === 'facts'}
          <FactsStudio />
        {:else if tab.id === 'tools'}
          <ToolsStudio />
        {:else if tab.id === 'items'}
          <ItemsPanel refreshSignal={itemsRefresh} />
        {:else}
          <EndpointExplorer
            {endpoints}
            {catalogState}
            error={catalogError}
            onRetry={loadCatalog}
            onMutated={() => (itemsRefresh += 1)}
          />
        {/if}
      {/if}
    </div>
  {/each}
</main>

<footer class="site-footer">
  <div class="shell footer-inner">
    <p>
      RestApiRust: REST API Rust dan Axum. Info API ada di
      <code>GET /api</code>, katalog endpoint di <code>GET /api/endpoints</code>.
    </p>
    <p class="footer-note">
      Data item disimpan in-memory dan hilang saat restart. Belum ada auth — jangan ekspos data
      sensitif.
    </p>
  </div>
</footer>

<style>
  .site-header {
    position: sticky;
    top: 0;
    z-index: 20;
    background: color-mix(in srgb, var(--surface) 92%, transparent);
    backdrop-filter: blur(10px);
    border-bottom: 1px solid var(--border);
  }

  .header-inner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px 24px;
    padding-block: 12px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .brand-mark {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 38px;
    height: 38px;
    border-radius: 10px;
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 800;
    font-size: 1.15rem;
    flex: none;
  }

  .brand-name {
    font-size: 1.18rem;
    font-weight: 800;
    line-height: 1.15;
  }

  .brand-sub {
    color: var(--muted);
    font-size: 0.84rem;
  }

  .theme-toggle {
    display: flex;
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
  }

  .theme-toggle button {
    min-height: 40px;
    min-width: 72px;
    padding: 8px 14px;
    border: none;
    background: var(--surface);
    color: var(--text);
    font-weight: 600;
    font-size: 0.88rem;
  }

  .theme-toggle button + button {
    border-left: 1px solid var(--border);
  }

  .theme-toggle button:hover {
    background: var(--surface-muted);
  }

  .theme-toggle button.active {
    background: var(--accent);
    color: var(--on-accent);
  }

  .main {
    display: flex;
    flex-direction: column;
    gap: 20px;
    padding-block: 24px 36px;
  }

  .hero {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    justify-content: space-between;
    gap: 20px 32px;
  }

  .hero-copy {
    flex: 1 1 420px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .hero h1 {
    font-size: clamp(1.55rem, 3.2vw, 2.25rem);
    letter-spacing: -0.025em;
    max-width: 68ch;
  }

  .hero-stats {
    display: flex;
    gap: 12px;
    margin: 0;
    flex: none;
  }

  .hero-stats > div {
    min-width: 108px;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
    box-shadow: var(--shadow-sm);
  }

  .hero-stats dt {
    color: var(--muted);
    font-size: 0.78rem;
    font-weight: 600;
  }

  .hero-stats dd {
    margin: 0;
    font-size: 1.55rem;
    font-weight: 800;
    line-height: 1.15;
  }

  .studio-tabs {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(172px, 100%), 1fr));
    gap: 10px;
  }

  .studio-tab {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
    color: var(--text);
    text-align: left;
    transition:
      border-color 140ms ease,
      background-color 140ms ease,
      transform 80ms ease;
  }

  .studio-tab:hover {
    background: var(--surface-muted);
    border-color: var(--border-strong);
  }

  .studio-tab:active {
    transform: translateY(1px);
  }

  .studio-tab.active {
    border-color: var(--accent);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .tab-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 36px;
    height: 36px;
    border-radius: 9px;
    background: var(--surface-muted);
    color: var(--muted);
    font-size: 0.9rem;
    font-weight: 700;
    flex: none;
  }

  .studio-tab.active .tab-icon {
    background: var(--accent);
    color: var(--on-accent);
  }

  .tab-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .tab-label {
    font-weight: 700;
    font-size: 0.96rem;
    line-height: 1.25;
  }

  .tab-hint {
    color: var(--muted);
    font-size: 0.78rem;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }

  .tab-panel {
    min-width: 0;
  }

  .tab-panel[hidden] {
    display: none;
  }

  .site-footer {
    border-top: 1px solid var(--border);
    padding-block: 20px 28px;
    color: var(--muted);
    font-size: 0.9rem;
  }

  .footer-inner {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 8px 24px;
  }

  .footer-note {
    font-size: 0.84rem;
  }

  @media (max-width: 640px) {
    .main {
      gap: 14px;
      padding-block: 16px 28px;
    }

    .hero {
      gap: 12px;
    }

    .hero h1 {
      font-size: 1.32rem;
    }

    .hero-stats {
      width: 100%;
      gap: 8px;
    }

    .hero-stats > div {
      flex: 1;
      min-width: 0;
      padding: 8px 10px;
    }

    .hero-stats dd {
      font-size: 1.15rem;
    }

    .studio-tabs {
      display: flex;
      gap: 8px;
      max-width: 100%;
      overflow-x: auto;
      scroll-snap-type: x proximity;
      -webkit-overflow-scrolling: touch;
      padding-bottom: 4px;
      scrollbar-width: thin;
    }

    .studio-tab {
      flex: 0 0 auto;
      min-width: 152px;
      scroll-snap-align: start;
      padding: 10px 12px;
    }

    .tab-hint {
      display: none;
    }

    .theme-toggle {
      margin-left: auto;
    }
  }
</style>
