<script lang="ts">
  import { onMount } from 'svelte';
  import { apiFetch, errorMessage, isSuccessStatus, NetworkError, parseJson } from './lib/api';
  import EndpointExplorer from './lib/components/EndpointExplorer.svelte';
  import HealthStrip from './lib/components/HealthStrip.svelte';
  import ItemsPanel from './lib/components/ItemsPanel.svelte';
  import type { CatalogData, EndpointMeta, Envelope } from './lib/types';

  type CatalogState = 'loading' | 'ready' | 'error';
  type Theme = 'light' | 'dark';

  let endpoints = $state<EndpointMeta[]>([]);
  let catalogState = $state<CatalogState>('loading');
  let catalogError = $state('');
  let itemsRefresh = $state(0);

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
    void loadCatalog();
  });

  let pluginCount = $derived(new Set(endpoints.map((e) => e.plugin)).size);
</script>

<a class="skip-link" href="#konten">Lewati ke konten</a>

<header class="site-header">
  <div class="shell header-inner">
    <div class="brand">
      <p class="brand-name">RestApiRust</p>
      <p class="brand-sub">Dashboard API</p>
    </div>
    <nav class="site-nav" aria-label="Bagian dashboard">
      <a href="#endpoint">Endpoint</a>
      <a href="#item">Item</a>
    </nav>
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
  <h1 class="visually-hidden">Dashboard RestApiRust</h1>

  <HealthStrip
    endpointCount={catalogState === 'ready' ? endpoints.length : null}
    pluginCount={catalogState === 'ready' ? pluginCount : null}
    {catalogState}
  />

  <EndpointExplorer
    {endpoints}
    {catalogState}
    error={catalogError}
    onRetry={loadCatalog}
    onMutated={() => (itemsRefresh += 1)}
  />

  <ItemsPanel refreshSignal={itemsRefresh} />
</main>

<footer class="site-footer">
  <div class="shell">
    <p>
      RestApiRust: REST API Rust dan Axum dengan plugin registry. Dashboard ini
      berbicara ke API yang sama dari origin yang sama. Root
      <code>/</code> adalah dashboard ini; info API ada di
      <code>GET /api</code>.
    </p>
  </div>
</footer>

<style>
  .site-header {
    background: var(--surface);
    border-bottom: 1px solid var(--border);
  }

  .header-inner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px 24px;
    padding-block: 14px;
  }

  .brand-name {
    font-size: 1.3rem;
    font-weight: 800;
    line-height: 1.15;
  }

  .brand-sub {
    color: var(--muted);
    font-size: 0.88rem;
  }

  .site-nav {
    display: flex;
    gap: 4px;
    margin-left: auto;
  }

  .site-nav a {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    padding: 10px 14px;
    border-radius: 6px;
    color: var(--text);
    font-weight: 600;
    text-decoration: none;
  }

  .site-nav a:hover {
    background: var(--surface-muted);
  }

  .theme-toggle {
    display: flex;
    border: 1px solid var(--border);
    border-radius: 6px;
    overflow: hidden;
  }

  .theme-toggle button {
    min-height: 44px;
    min-width: 76px;
    padding: 10px 14px;
    border: none;
    background: var(--surface);
    color: var(--text);
    font-weight: 600;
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
    gap: 24px;
    padding-block: 24px 32px;
  }

  .site-footer {
    border-top: 1px solid var(--border);
    padding-block: 20px 28px;
    color: var(--muted);
    font-size: 0.92rem;
  }

  @media (max-width: 560px) {
    .site-nav {
      margin-left: 0;
      order: 3;
      width: 100%;
    }

    .theme-toggle {
      margin-left: auto;
    }
  }
</style>
