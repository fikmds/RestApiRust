<script lang="ts">
  import { formatParamValue } from '../format';
  import type { EndpointMeta } from '../types';
  import MethodChip from './MethodChip.svelte';
  import TryIt from './TryIt.svelte';

  let {
    endpoints,
    catalogState,
    error,
    onRetry,
    onMutated,
  }: {
    endpoints: EndpointMeta[];
    catalogState: 'loading' | 'ready' | 'error';
    error: string;
    onRetry: () => void;
    onMutated: () => void;
  } = $props();

  let search = $state('');
  let methodFilter = $state('');
  let pluginFilter = $state('');
  let categoryFilter = $state('');
  let selectedKey = $state('');

  function keyOf(endpoint: EndpointMeta): string {
    return `${endpoint.method} ${endpoint.path}`;
  }

  let methods = $derived([...new Set(endpoints.map((e) => e.method))]);
  let plugins = $derived([...new Set(endpoints.map((e) => e.plugin))]);
  let categories = $derived([...new Set(endpoints.map((e) => e.category))]);

  let filtered = $derived.by(() => {
    const needle = search.trim().toLowerCase();
    return endpoints.filter((endpoint) => {
      if (methodFilter && endpoint.method !== methodFilter) return false;
      if (pluginFilter && endpoint.plugin !== pluginFilter) return false;
      if (categoryFilter && endpoint.category !== categoryFilter) return false;
      if (!needle) return true;
      const haystack =
        `${endpoint.method} ${endpoint.path} ${endpoint.plugin} ${endpoint.category} ${endpoint.summary} ${endpoint.description}`.toLowerCase();
      return haystack.includes(needle);
    });
  });

  let selected = $derived(
    filtered.find((e) => keyOf(e) === selectedKey) ??
      endpoints.find((e) => keyOf(e) === selectedKey) ??
      filtered[0] ??
      null,
  );

  function resetFilters() {
    search = '';
    methodFilter = '';
    pluginFilter = '';
    categoryFilter = '';
  }

  const LOCATION_LABEL: Record<string, string> = {
    path: 'path',
    query: 'query',
    header: 'header',
    body: 'body',
  };
</script>

<section
  class="panel"
  id="endpoint"
  aria-labelledby="endpoint-title"
  aria-busy={catalogState === 'loading'}
>
  <div class="section-head">
    <h2 id="endpoint-title">Endpoint</h2>
    <p>
      Katalog asli dari <code>GET /api/endpoints</code>. Pilih endpoint untuk
      melihat parameternya dan mencoba request.
    </p>
  </div>

  {#if catalogState === 'loading'}
    <p class="notice" aria-live="polite">Memuat katalog endpoint...</p>
  {:else if catalogState === 'error'}
    <div class="notice notice-error" role="alert">
      <p><strong>Katalog endpoint gagal dimuat.</strong> {error}</p>
      <button type="button" class="btn btn-small retry" onclick={onRetry}>
        Coba lagi
      </button>
    </div>
  {:else}
    <form
      class="filters"
      onsubmit={(event) => event.preventDefault()}
      aria-label="Filter endpoint"
    >
      <div class="field filter-search">
        <label for="endpoint-search">Cari endpoint</label>
        <input
          id="endpoint-search"
          class="input"
          type="search"
          bind:value={search}
          placeholder="Misalnya items, health, TRACE"
          autocomplete="off"
        />
      </div>
      <div class="field">
        <label for="endpoint-method">Method</label>
        <select id="endpoint-method" class="input" bind:value={methodFilter}>
          <option value="">Semua method</option>
          {#each methods as method (method)}
            <option value={method}>{method}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label for="endpoint-plugin">Plugin</label>
        <select id="endpoint-plugin" class="input" bind:value={pluginFilter}>
          <option value="">Semua plugin</option>
          {#each plugins as plugin (plugin)}
            <option value={plugin}>{plugin}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label for="endpoint-category">Kategori</label>
        <select
          id="endpoint-category"
          class="input"
          bind:value={categoryFilter}
        >
          <option value="">Semua kategori</option>
          {#each categories as category (category)}
            <option value={category}>{category}</option>
          {/each}
        </select>
      </div>
      <button type="button" class="btn filter-reset" onclick={resetFilters}>
        Reset filter
      </button>
    </form>

    <p class="result-count" aria-live="polite">
      Menampilkan {filtered.length} dari {endpoints.length} endpoint.
    </p>

    {#if filtered.length === 0}
      <div class="notice">
        <p>
          Tidak ada endpoint yang cocok dengan filter ini. Longgarkan kata
          kunci atau reset filter.
        </p>
        <button type="button" class="btn btn-small retry" onclick={resetFilters}>
          Reset filter
        </button>
      </div>
    {:else}
      <div class="explorer">
        <ul class="endpoint-list">
          {#each filtered as endpoint (keyOf(endpoint))}
            <li>
              <button
                type="button"
                class="endpoint-button"
                class:selected={selected !== null &&
                  keyOf(selected) === keyOf(endpoint)}
                aria-current={selected !== null &&
                keyOf(selected) === keyOf(endpoint)
                  ? 'true'
                  : undefined}
                onclick={() => (selectedKey = keyOf(endpoint))}
              >
                <MethodChip method={endpoint.method} />
                <span class="endpoint-text">
                  <span class="mono endpoint-path">{endpoint.path}</span>
                  <span class="endpoint-summary">{endpoint.summary}</span>
                </span>
              </button>
            </li>
          {/each}
        </ul>

        {#if selected}
          <article class="endpoint-detail" aria-label="Detail endpoint">
            <div class="detail-head">
              <MethodChip method={selected.method} />
              <h3 class="mono detail-path">{selected.path}</h3>
            </div>
            <p class="detail-summary">{selected.summary}</p>
            {#if selected.description}
              <p class="detail-description">{selected.description}</p>
            {/if}
            <p class="detail-plugin">
              Plugin: <span class="tag">{selected.plugin}</span>
              Kategori: <span class="tag">{selected.category}</span>
            </p>

            {#if selected.params.length === 0}
              <p class="notice">Endpoint ini tidak punya parameter.</p>
            {:else}
              <div class="table-wrap">
                <table class="data-table param-table">
                  <thead>
                    <tr>
                      <th scope="col">Nama</th>
                      <th scope="col">Letak</th>
                      <th scope="col">Tipe</th>
                      <th scope="col">Wajib</th>
                      <th scope="col">Keterangan</th>
                      <th scope="col">Contoh / default</th>
                    </tr>
                  </thead>
                  <tbody>
                    {#each selected.params as param (`${param.location}:${param.name}`)}
                      <tr>
                        <td data-label="Nama">
                          <span class="mono">{param.name}</span>
                        </td>
                        <td data-label="Letak">
                          {LOCATION_LABEL[param.location] ?? param.location}
                        </td>
                        <td data-label="Tipe">{param.type}</td>
                        <td data-label="Wajib">
                          {param.required ? 'Ya' : 'Tidak'}
                        </td>
                        <td data-label="Keterangan">
                          {param.description || '-'}
                        </td>
                        <td data-label="Contoh / default">
                          {#if param.example !== undefined || param.default !== undefined}
                            <span class="mono">
                              {formatParamValue(param.example ?? param.default)}
                            </span>
                            {#if param.default !== undefined && param.example !== undefined}
                              <span class="default-note">
                                default {formatParamValue(param.default)}
                              </span>
                            {/if}
                          {:else}
                            -
                          {/if}
                        </td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            {/if}

            {#key keyOf(selected)}
              <TryIt endpoint={selected} {onMutated} />
            {/key}
          </article>
        {/if}
      </div>
    {/if}
  {/if}
</section>

<style>
  .section-head {
    margin-bottom: 16px;
  }

  .section-head p {
    color: var(--muted);
    margin-top: 4px;
  }

  .retry {
    margin-top: 12px;
  }

  .filters {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(180px, 100%), 1fr));
    gap: 14px;
    align-items: end;
  }

  .filter-search {
    grid-column: span 2;
  }

  @media (max-width: 560px) {
    .filter-search {
      grid-column: span 1;
    }
  }

  .result-count {
    color: var(--muted);
    margin-block: 14px;
  }

  .explorer {
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 7fr);
    gap: 24px;
    align-items: start;
  }

  @media (max-width: 900px) {
    .explorer {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  .endpoint-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: 720px;
    overflow-y: auto;
    padding-right: 4px;
  }

  @media (max-width: 900px) {
    .endpoint-list {
      max-height: 360px;
    }
  }

  .endpoint-button {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 56px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    text-align: left;
  }

  .endpoint-button:hover {
    background: var(--surface-muted);
  }

  .endpoint-button.selected {
    border-color: var(--accent);
    border-width: 2px;
    background: var(--accent-soft);
    padding: 9px 11px;
  }

  .endpoint-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .endpoint-path {
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .endpoint-summary {
    color: var(--muted);
    font-size: 0.88rem;
    overflow-wrap: anywhere;
  }

  .endpoint-detail {
    min-width: 0;
  }

  .detail-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
  }

  .detail-path {
    font-size: 1.15rem;
    overflow-wrap: anywhere;
  }

  .detail-summary {
    font-weight: 600;
    margin-top: 8px;
  }

  .detail-description {
    color: var(--muted);
    margin-top: 4px;
  }

  .detail-plugin {
    margin-top: 12px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .table-wrap {
    margin-top: 16px;
  }

  .param-table {
    table-layout: fixed;
  }

  .param-table th,
  .param-table td {
    padding-inline: 8px;
    overflow-wrap: anywhere;
  }

  .param-table th {
    white-space: normal;
  }

  .param-table th:nth-child(1) {
    width: 17%;
  }

  .param-table th:nth-child(2) {
    width: 11%;
  }

  .param-table th:nth-child(3) {
    width: 12%;
  }

  .param-table th:nth-child(4) {
    width: 10%;
  }

  .param-table th:nth-child(5) {
    width: 30%;
  }

  .param-table th:nth-child(6) {
    width: 20%;
  }

  .param-table td:nth-child(-n + 4) {
    white-space: normal;
  }

  .param-table th:nth-child(5),
  .param-table th:nth-child(6) {
    white-space: normal;
  }

  .default-note {
    display: block;
    color: var(--muted);
    font-size: 0.82rem;
  }

  /* Tabel parameter menjadi blok berlabel di layar sempit. */
  @media (max-width: 640px) {
    .param-table thead {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip: rect(0 0 0 0);
    }

    .param-table,
    .param-table tbody,
    .param-table tr,
    .param-table td {
      display: block;
      width: 100%;
    }

    .param-table tr {
      border: 1px solid var(--border);
      border-radius: 6px;
      padding: 8px 12px;
      margin-bottom: 10px;
    }

    .param-table td {
      border-bottom: none;
      padding: 4px 0;
    }

    .param-table td::before {
      content: attr(data-label);
      display: block;
      color: var(--muted);
      font-size: 0.8rem;
      font-weight: 600;
    }
  }
</style>
