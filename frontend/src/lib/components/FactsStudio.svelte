<script lang="ts">
  import {
    apiFetch,
    errorMessage,
    isSuccessStatus,
    NetworkError,
    parseJson,
    type ApiResponse,
  } from '../api';
  import { formatCompactNumber } from '../format';
  import type {
    Envelope,
    FactsSearchResult,
    OnThisDayResult,
    QuotesResult,
    RandomFactResult,
  } from '../types';
  import ApiInspector from './ApiInspector.svelte';

  type Mode = 'search' | 'random' | 'onthisday' | 'quotes';

  let mode = $state<Mode>('search');
  let loading = $state(false);
  let error = $state('');
  let fieldErrors = $state<Record<string, string>>({});
  let lastUrl = $state('');
  let lastResponse = $state<ApiResponse | null>(null);
  let controller: AbortController | null = null;
  let requestSeq = 0;

  // Pencarian fakta
  let searchQuery = $state('');
  let searchLang = $state('all');
  let searchCategory = $state('');
  let includeWiki = $state(true);
  let searchLimit = $state(10);

  // Fakta acak
  let randomLang = $state('id');
  let randomCategory = $state('');
  let randomSource = $state('auto');

  // On this day
  const today = new Date();
  let otdMonth = $state(today.getUTCMonth() + 1);
  let otdDay = $state(today.getUTCDate());
  let otdKind = $state('events');
  let otdLang = $state('en');
  let otdLimit = $state(10);

  // Kutipan
  let quoteQuery = $state('');
  let quoteLang = $state('all');
  let quoteLimit = $state(5);

  let searchRes = $state<FactsSearchResult | null>(null);
  let randomRes = $state<RandomFactResult | null>(null);
  let otdRes = $state<OnThisDayResult | null>(null);
  let quotesRes = $state<QuotesResult | null>(null);

  let hasResult = $derived(
    Boolean(searchRes || randomRes || otdRes || quotesRes),
  );

  const MODES: Record<Mode, { label: string; hint: string; examples: string[] }> = {
    search: {
      label: 'Cari Fakta',
      hint: 'Gabungan fakta terkurasi ID/EN dan ringkasan Wikipedia.',
      examples: ['kopi', 'antariksa', 'sejarah indonesia'],
    },
    random: {
      label: 'Fakta Acak',
      hint: 'Ambil satu fakta unik acak dari database terkurasi atau live.',
      examples: [],
    },
    onthisday: {
      label: 'Hari Ini dalam Sejarah',
      hint: 'Peristiwa, kelahiran, kematian, atau hari libur pada tanggal tertentu.',
      examples: [],
    },
    quotes: {
      label: 'Kutipan',
      hint: 'Cari kutipan inspiratif, teknologi, sains, dan kebijaksanaan.',
      examples: ['code', 'sains', 'kehidupan'],
    },
  };

  const CATEGORIES = ['', 'sains', 'sejarah', 'teknologi', 'alam', 'budaya', 'unik'];

  function clearFieldError(key: string) {
    if (!fieldErrors[key]) return;
    const next = { ...fieldErrors };
    delete next[key];
    fieldErrors = next;
  }

  function focusField(id: string) {
    const el = document.getElementById(id);
    if (el instanceof HTMLElement) {
      el.focus();
      if (el instanceof HTMLInputElement) el.select();
    }
  }

  function cancel() {
    controller?.abort();
  }

  function hideImage(event: Event) {
    const img = event.currentTarget as HTMLImageElement | null;
    if (img) img.hidden = true;
  }
  function showImage(event: Event) {
    (event.currentTarget as HTMLImageElement).hidden = false;
  }

  function switchMode(next: Mode) {
    if (loading) return;
    requestSeq += 1;
    controller?.abort();
    controller = null;
    mode = next;
    error = '';
    fieldErrors = {};
    lastResponse = null;
    searchRes = null;
    randomRes = null;
    otdRes = null;
    quotesRes = null;
  }

  function tryExample(sample: string) {
    if (loading) return;
    if (mode === 'quotes') {
      quoteQuery = sample;
    } else {
      searchQuery = sample;
    }
    void run();
  }

  async function run(event?: SubmitEvent) {
    event?.preventDefault();
    error = '';
    const errors: Record<string, string> = {};
    if (mode === 'search') {
      if (!searchQuery.trim()) {
        errors.q = 'Masukkan kata kunci fakta terlebih dahulu.';
      }
    } else if (mode === 'onthisday') {
      const month = Number(otdMonth);
      const day = Number(otdDay);
      const limit = Number(otdLimit);
      if (!Number.isInteger(month) || month < 1 || month > 12) {
        errors.month = 'Bulan harus 1 sampai 12.';
      }
      if (!Number.isInteger(day) || day < 1 || day > 31) {
        errors.day = 'Tanggal harus 1 sampai 31.';
      }
      if (!Number.isInteger(limit) || limit < 1 || limit > 25) {
        errors.limit = 'Limit harus 1 sampai 25.';
      }
    } else if (mode === 'quotes') {
      const limit = Number(quoteLimit);
      if (!Number.isInteger(limit) || limit < 1 || limit > 20) {
        errors.limit = 'Jumlah harus 1 sampai 20.';
      }
    }
    fieldErrors = errors;
    if (Object.keys(errors).length > 0) {
      const ids: Record<string, string> = {
        q: 'facts-q',
        month: 'facts-month',
        day: 'facts-day',
        limit: mode === 'quotes' ? 'facts-quote-limit' : 'facts-otd-limit',
      };
      const first = Object.keys(errors)[0];
      if (first && ids[first]) focusField(ids[first]);
      return;
    }

    const requestMode = mode;
    const seq = ++requestSeq;
    controller?.abort();
    const current = new AbortController();
    controller = current;
    error = '';

    const params = new URLSearchParams();
    let endpoint = '';

    if (requestMode === 'search') {
      const q = searchQuery.trim();
      params.set('q', q);
      params.set('lang', searchLang);
      if (searchCategory) params.set('category', searchCategory);
      params.set('include_wiki', String(includeWiki));
      params.set('limit', String(searchLimit));
      endpoint = `/api/facts/search?${params.toString()}`;
    } else if (requestMode === 'random') {
      params.set('lang', randomLang);
      if (randomCategory) params.set('category', randomCategory);
      params.set('source', randomSource);
      endpoint = `/api/facts/random?${params.toString()}`;
    } else if (requestMode === 'onthisday') {
      params.set('month', String(otdMonth));
      params.set('day', String(otdDay));
      params.set('kind', otdKind);
      params.set('lang', otdLang);
      params.set('limit', String(otdLimit));
      endpoint = `/api/facts/onthisday?${params.toString()}`;
    } else {
      const q = quoteQuery.trim();
      if (q) params.set('q', q);
      params.set('lang', quoteLang);
      params.set('limit', String(quoteLimit));
      endpoint = `/api/facts/quotes?${params.toString()}`;
    }

    loading = true;
    lastUrl = endpoint;
    try {
      const res = await apiFetch(endpoint, {
        timeoutMs: 12_000,
        signal: current.signal,
      });
      if (seq !== requestSeq) return;
      lastResponse = res;
      if (!isSuccessStatus(res.status)) {
        error = errorMessage(res);
        return;
      }
      const json = parseJson(res.bodyText) as Envelope<unknown> | null;
      const data = json?.data;
      if (requestMode === 'search') searchRes = data as FactsSearchResult;
      else if (requestMode === 'random') randomRes = data as RandomFactResult;
      else if (requestMode === 'onthisday') otdRes = data as OnThisDayResult;
      else quotesRes = data as QuotesResult;
    } catch (err) {
      if (seq !== requestSeq) return;
      if (err instanceof NetworkError && err.kind === 'canceled') return;
      error = err instanceof NetworkError ? err.message : 'Gagal mengambil data fakta.';
    } finally {
      if (seq === requestSeq) {
        loading = false;
        controller = null;
      }
    }
  }
</script>

<div class="studio-card" aria-busy={loading} aria-labelledby="facts-title">
  <div class="studio-head">
    <div>
      <h2 id="facts-title">Jelajahi fakta dan pengetahuan</h2>
      <p class="hint">
        Jelajahi fakta unik terkurasi, ringkasan Wikipedia, peristiwa sejarah hari ini, dan
        kumpulan kutipan dalam satu tempat.
      </p>
    </div>
  </div>

  <div class="pill-tabs" role="group" aria-label="Mode fakta">
    {#each Object.entries(MODES) as [id, meta] (id)}
      <button
        type="button"
        aria-pressed={mode === id}
        class="pill-tab"
        class:active={mode === id}
        disabled={loading}
        onclick={() => switchMode(id as Mode)}
      >
        {meta.label}
      </button>
    {/each}
  </div>

  <p class="hint">{MODES[mode].hint}</p>

  <form class="facts-form" novalidate onsubmit={run}>
    {#if mode === 'search'}
      <div class="field main-field">
        <label for="facts-q">Topik / Kata Kunci</label>
        <input
          id="facts-q"
          class="input"
          type="search"
          bind:value={searchQuery}
          placeholder="Misal: kopi, antariksa, sejarah indonesia"
          autocomplete="off"
          enterkeyhint="search"
          aria-invalid={fieldErrors.q ? 'true' : undefined}
          aria-describedby={fieldErrors.q ? 'facts-q-error' : undefined}
          oninput={() => clearFieldError('q')}
        />
        {#if fieldErrors.q}
          <p class="error-text" id="facts-q-error">{fieldErrors.q}</p>
        {/if}
      </div>
      <div class="field opt-field">
        <label for="facts-lang">Bahasa</label>
        <select id="facts-lang" class="input" bind:value={searchLang}>
          <option value="all">Semua</option>
          <option value="id">Indonesia</option>
          <option value="en">English</option>
        </select>
      </div>
      <div class="field opt-field">
        <label for="facts-cat">Kategori</label>
        <select id="facts-cat" class="input" bind:value={searchCategory}>
          {#each CATEGORIES as cat (cat)}
            <option value={cat}>{cat ? cat : 'Semua kategori'}</option>
          {/each}
        </select>
      </div>
      <div class="field opt-field">
        <label for="facts-limit">Limit Lokal</label>
        <select id="facts-limit" class="input" bind:value={searchLimit}>
          <option value={5}>5</option>
          <option value={10}>10</option>
          <option value={20}>20</option>
          <option value={30}>30</option>
        </select>
      </div>
      <label class="check-field">
        <input type="checkbox" bind:checked={includeWiki} />
        <span>Sertakan Wikipedia</span>
      </label>
    {:else if mode === 'random'}
      <div class="field opt-field">
        <label for="facts-random-lang">Bahasa</label>
        <select id="facts-random-lang" class="input" bind:value={randomLang}>
          <option value="id">Indonesia</option>
          <option value="en">English</option>
          <option value="all">Semua</option>
        </select>
      </div>
      <div class="field opt-field">
        <label for="facts-random-cat">Kategori</label>
        <select id="facts-random-cat" class="input" bind:value={randomCategory}>
          {#each CATEGORIES as cat (cat)}
            <option value={cat}>{cat ? cat : 'Semua kategori'}</option>
          {/each}
        </select>
      </div>
      <div class="field opt-field">
        <label for="facts-random-source">Sumber</label>
        <select id="facts-random-source" class="input" bind:value={randomSource}>
          <option value="auto">Auto</option>
          <option value="curated">Kurasi Lokal</option>
          <option value="live">Live Wikipedia</option>
        </select>
      </div>
    {:else if mode === 'onthisday'}
      <div class="field num-field">
        <label for="facts-month">Bulan (1-12)</label>
        <input
          id="facts-month"
          class="input"
          type="number"
          min="1"
          max="12"
          bind:value={otdMonth}
          enterkeyhint="next"
          aria-invalid={fieldErrors.month ? 'true' : undefined}
          aria-describedby={fieldErrors.month ? 'facts-month-error' : undefined}
          oninput={() => clearFieldError('month')}
        />
        {#if fieldErrors.month}
          <p class="error-text" id="facts-month-error">{fieldErrors.month}</p>
        {/if}
      </div>
      <div class="field num-field">
        <label for="facts-day">Tanggal (1-31)</label>
        <input
          id="facts-day"
          class="input"
          type="number"
          min="1"
          max="31"
          bind:value={otdDay}
          enterkeyhint="next"
          aria-invalid={fieldErrors.day ? 'true' : undefined}
          aria-describedby={fieldErrors.day ? 'facts-day-error' : undefined}
          oninput={() => clearFieldError('day')}
        />
        {#if fieldErrors.day}
          <p class="error-text" id="facts-day-error">{fieldErrors.day}</p>
        {/if}
      </div>
      <div class="field opt-field">
        <label for="facts-kind">Jenis</label>
        <select id="facts-kind" class="input" bind:value={otdKind}>
          <option value="events">Peristiwa</option>
          <option value="births">Kelahiran</option>
          <option value="deaths">Kematian</option>
          <option value="holidays">Hari Libur</option>
        </select>
      </div>
      <div class="field opt-field">
        <label for="facts-otd-lang">Bahasa Feed</label>
        <select id="facts-otd-lang" class="input" bind:value={otdLang}>
          <option value="en">English</option>
          <option value="id">Indonesia</option>
        </select>
      </div>
      <div class="field num-field">
        <label for="facts-otd-limit">Limit</label>
        <input
          id="facts-otd-limit"
          class="input"
          type="number"
          min="1"
          max="25"
          bind:value={otdLimit}
          enterkeyhint="done"
          aria-invalid={fieldErrors.limit ? 'true' : undefined}
          aria-describedby={fieldErrors.limit ? 'facts-otd-limit-error' : undefined}
          oninput={() => clearFieldError('limit')}
        />
        {#if fieldErrors.limit}
          <p class="error-text" id="facts-otd-limit-error">{fieldErrors.limit}</p>
        {/if}
      </div>
    {:else}
      <div class="field main-field">
        <label for="facts-quote-q">Kata Kunci (opsional)</label>
        <input
          id="facts-quote-q"
          class="input"
          type="search"
          bind:value={quoteQuery}
          placeholder="Misal: code, sains, kehidupan"
          autocomplete="off"
          enterkeyhint="search"
        />
      </div>
      <div class="field opt-field">
        <label for="facts-quote-lang">Bahasa</label>
        <select id="facts-quote-lang" class="input" bind:value={quoteLang}>
          <option value="all">Semua</option>
          <option value="id">Indonesia</option>
          <option value="en">English</option>
        </select>
      </div>
      <div class="field num-field">
        <label for="facts-quote-limit">Jumlah</label>
        <input
          id="facts-quote-limit"
          class="input"
          type="number"
          min="1"
          max="20"
          bind:value={quoteLimit}
          enterkeyhint="done"
          aria-invalid={fieldErrors.limit ? 'true' : undefined}
          aria-describedby={fieldErrors.limit ? 'facts-quote-limit-error' : undefined}
          oninput={() => clearFieldError('limit')}
        />
        {#if fieldErrors.limit}
          <p class="error-text" id="facts-quote-limit-error">{fieldErrors.limit}</p>
        {/if}
      </div>
    {/if}

    <div class="submit-field form-actions">
      <button type="submit" class="btn btn-primary" disabled={loading}>
        {loading
          ? 'Memuat...'
          : mode === 'random'
            ? 'Ambil Fakta'
            : mode === 'onthisday'
              ? 'Lihat Peristiwa'
              : mode === 'quotes'
                ? 'Cari Kutipan'
                : 'Cari Fakta'}
      </button>
      {#if loading}
        <button type="button" class="btn btn-small" onclick={cancel}>Batal</button>
        {#if hasResult}
          <span class="updating" role="status">Memperbarui…</span>
        {/if}
      {/if}
    </div>
  </form>

  {#if MODES[mode].examples.length > 0}
    <div class="quick-chips">
      <span class="hint">Contoh:</span>
      {#each MODES[mode].examples as ex (ex)}
        <button
          type="button"
          class="quick-chip"
          disabled={loading}
          onclick={() => tryExample(ex)}
        >
          {ex}
        </button>
      {/each}
    </div>
  {/if}

  {#if error}
    <div class="notice notice-error" role="alert">
      <p>{error}</p>
      <button type="button" class="btn btn-small retry" onclick={() => void run()}>
        Coba lagi
      </button>
    </div>
  {/if}

  {#if searchRes}
    <div class="summary-row">
      <span class="tag">Kata kunci: "{searchRes.query}"</span>
      <span class="tag">{searchRes.total_local} fakta lokal</span>
      <span class="tag">{searchRes.total_wiki} ringkasan wiki ({searchRes.wiki_status})</span>
      {#if searchRes.category}
        <span class="cat-badge cat-facts">{searchRes.category}</span>
      {/if}
    </div>

    {#if searchRes.local_facts.length > 0}
      <h4 class="sub-title">Fakta Terkurasi</h4>
      <div class="cards-grid">
        {#each searchRes.local_facts as fact (fact.id)}
          <article class="subcard result-card">
            <div class="badges-row">
              <span class="cat-badge cat-facts">{fact.category}</span>
              <span class="tag">{fact.lang.toUpperCase()}</span>
            </div>
            <h4>{fact.title}</h4>
            <p class="snippet">{fact.fact}</p>
            {#if fact.tags.length > 0}
              <div class="badges-row">
                {#each fact.tags as tag (tag)}
                  <span class="tag">#{tag}</span>
                {/each}
              </div>
            {/if}
            <p class="hint">Sumber: {fact.source}</p>
          </article>
        {/each}
      </div>
    {/if}

    {#if searchRes.wiki_facts.length > 0}
      <h4 class="sub-title">Ringkasan Wikipedia</h4>
      <div class="cards-grid">
        {#each searchRes.wiki_facts as wiki (wiki.url)}
          <article class="subcard result-card">
            <div class="wiki-head">
              {#if wiki.thumbnail}
                <img
                  class="wiki-thumb"
                  src={wiki.thumbnail}
                  alt={`Gambar artikel ${wiki.title}`}
                  loading="lazy"
                  referrerpolicy="no-referrer"
                  onerror={hideImage} onload={showImage}
                />
              {/if}
              <div>
                <h4>{wiki.title}</h4>
                {#if wiki.description}
                  <p class="hint">{wiki.description}</p>
                {/if}
              </div>
            </div>
            <p class="snippet">{wiki.extract}</p>
            <div class="card-foot">
              <span class="tag">{wiki.lang.toUpperCase()}</span>
              <a class="btn btn-small" href={wiki.url} target="_blank" rel="noopener noreferrer">
                Buka Wikipedia
              </a>
            </div>
          </article>
        {/each}
      </div>
    {/if}

    {#if searchRes.local_facts.length === 0 && searchRes.wiki_facts.length === 0}
      <div class="notice">
        <p>Tidak ada fakta yang cocok. Coba kata kunci atau kategori lain.</p>
        <button type="button" class="btn btn-small retry" onclick={() => focusField('facts-q')}>
          Ubah kata kunci
        </button>
      </div>
    {/if}
  {/if}

  {#if randomRes}
    <div class="subcard result-card">
      <div class="badges-row">
        <span class="cat-badge cat-facts">Fakta Acak</span>
        <span class="cat-badge">{randomRes.category}</span>
        <span class="tag">{randomRes.lang.toUpperCase()}</span>
        <span class="tag">{randomRes.origin}</span>
      </div>
      <h4>{randomRes.title}</h4>
      <p class="fact-text">{randomRes.fact}</p>
      <p class="hint">
        Sumber: {randomRes.source}
        {#if randomRes.source_url}
          ·
          <a href={randomRes.source_url} target="_blank" rel="noopener noreferrer">
            Buka sumber
          </a>
        {/if}
      </p>
    </div>
  {/if}

  {#if otdRes}
    <p class="hint">
      {formatCompactNumber(otdRes.total)} entri untuk tanggal
      {otdRes.day}/{otdRes.month} ({otdRes.kind}, {otdRes.lang}).
    </p>
    {#if otdRes.entries.length === 0}
      <div class="notice">
        <p>Tidak ada peristiwa untuk tanggal ini.</p>
        <button type="button" class="btn btn-small retry" onclick={() => focusField('facts-month')}>
          Coba tanggal lain
        </button>
      </div>
    {:else}
      <div class="otd-list">
        {#each otdRes.entries as entry, idx (`${entry.year ?? 'x'}:${idx}`)}
          <article class="subcard result-card">
            <div class="badges-row">
              {#if entry.year !== null}
                <span class="cat-badge cat-facts">{entry.year}</span>
              {/if}
              <span class="tag">{otdRes.kind}</span>
            </div>
            <p class="fact-text">{entry.text}</p>
            {#if entry.pages.length > 0}
              <div class="badges-row">
                {#each entry.pages as page (page.url ?? page.title)}
                  {#if page.url}
                    <a
                      class="btn btn-small"
                      href={page.url}
                      target="_blank"
                      rel="noopener noreferrer"
                    >
                      {page.title}
                    </a>
                  {:else}
                    <span class="tag">{page.title}</span>
                  {/if}
                {/each}
              </div>
            {/if}
          </article>
        {/each}
      </div>
    {/if}
  {/if}

  {#if quotesRes}
    <p class="hint">
      {quotesRes.total} kutipan ditemukan{quotesRes.query ? ` untuk "${quotesRes.query}"` : ''}.
    </p>
    {#if quotesRes.quotes.length === 0}
      <div class="notice">
        <p>Tidak ada kutipan yang cocok.</p>
        <button type="button" class="btn btn-small retry" onclick={() => focusField('facts-quote-q')}>
          Ubah kata kunci
        </button>
      </div>
    {:else}
      <div class="cards-grid">
        {#each quotesRes.quotes as quote, idx (quote.text + idx)}
          <article class="subcard result-card quote-card">
            <blockquote class="quote-text">"{quote.text}"</blockquote>
            <p class="quote-author">— {quote.author}</p>
            <div class="badges-row">
              <span class="cat-badge cat-facts">{quote.category}</span>
              <span class="tag">{quote.lang.toUpperCase()}</span>
            </div>
          </article>
        {/each}
      </div>
    {/if}
  {/if}

  {#if lastResponse}
    <ApiInspector method="GET" url={lastUrl} response={lastResponse} />
  {/if}
</div>

<style>
  .facts-form {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: end;
  }

  .main-field {
    flex: 1 1 260px;
  }

  .opt-field {
    flex: 0 1 170px;
  }

  .num-field {
    flex: 0 1 110px;
  }

  .submit-field {
    flex: none;
  }

  .check-field {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-height: 40px;
    padding-bottom: 2px;
    font-weight: 600;
    font-size: 0.9rem;
  }

  .summary-row,
  .badges-row,
  .card-foot {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }

  .sub-title {
    font-size: 1rem;
    margin-top: 4px;
  }

  .snippet,
  .fact-text {
    font-size: 0.92rem;
    color: var(--text);
    line-height: 1.55;
    overflow-wrap: anywhere;
  }

  .snippet {
    color: var(--muted);
  }

  .wiki-head {
    display: flex;
    gap: 12px;
    align-items: center;
  }

  .wiki-thumb {
    width: 64px;
    height: 64px;
    aspect-ratio: 1 / 1;
    border-radius: 8px;
    object-fit: cover;
    flex: none;
    border: 1px solid var(--border);
  }

  .otd-list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .quote-card {
    justify-content: space-between;
  }

  .quote-text {
    margin: 0;
    font-size: 0.98rem;
    font-style: italic;
    line-height: 1.55;
  }

  .quote-author {
    font-weight: 700;
    font-size: 0.9rem;
    color: var(--muted);
  }
</style>
