<script lang="ts">
  import {
    apiFetch,
    errorMessage,
    isSuccessStatus,
    NetworkError,
    parseJson,
    type ApiResponse,
  } from '../api';
  import { formatCompactNumber, formatDuration } from '../format';
  import type {
    BookSearchResult,
    CratesSearchResult,
    DictionaryResult,
    Envelope,
    GitHubSearchResult,
    MusicSearchResult,
    WikipediaSearchResult,
  } from '../types';
  import ApiInspector from './ApiInspector.svelte';

  type Engine = 'wikipedia' | 'github' | 'crates' | 'music' | 'books' | 'dictionary';

  let engine = $state<Engine>('wikipedia');
  let queryText = $state('');
  let wikiLang = $state('id');
  let ghSort = $state('stars');
  let musicMedia = $state('music');
  let limit = $state(8);

  let loading = $state(false);
  let error = $state('');
  let lastUrl = $state('');
  let lastResponse = $state<ApiResponse | null>(null);

  let wikiRes = $state<WikipediaSearchResult | null>(null);
  let ghRes = $state<GitHubSearchResult | null>(null);
  let cratesRes = $state<CratesSearchResult | null>(null);
  let musicRes = $state<MusicSearchResult | null>(null);
  let booksRes = $state<BookSearchResult | null>(null);
  let dictRes = $state<DictionaryResult | null>(null);

  const ENGINES: Record<Engine, { label: string; placeholder: string; examples: string[] }> = {
    wikipedia: {
      label: 'Wikipedia',
      placeholder: 'Cari artikel Wikipedia (misal: Kopi, Majapahit, Kuantum)...',
      examples: ['Kopi', 'Majapahit', 'Bahasa pemrograman Rust'],
    },
    github: {
      label: 'GitHub Repos',
      placeholder: 'Cari repo GitHub (misal: axum, svelte, cli)...',
      examples: ['axum', 'svelte 5', 'rust cli'],
    },
    crates: {
      label: 'Crates.io (Rust)',
      placeholder: 'Cari library Rust di crates.io...',
      examples: ['axum', 'tokio', 'reqwest'],
    },
    music: {
      label: 'Musik & Podcast',
      placeholder: 'Cari lagu, artis, atau podcast...',
      examples: ['Coldplay', 'Tulus', 'Lofi'],
    },
    books: {
      label: 'Buku (OpenLibrary)',
      placeholder: 'Cari judul buku atau penulis...',
      examples: ['The Rust Programming Language', 'Clean Code', 'Cosmos'],
    },
    dictionary: {
      label: 'Kamus Inggris',
      placeholder: 'Masukkan 1 kata bahasa Inggris (misal: serendipity)...',
      examples: ['serendipity', 'ephemeral', 'resilience'],
    },
  };

  function clearResults() {
    error = '';
    wikiRes = null;
    ghRes = null;
    cratesRes = null;
    musicRes = null;
    booksRes = null;
    dictRes = null;
    lastResponse = null;
  }

  function switchEngine(next: Engine) {
    engine = next;
    clearResults();
  }

  function tryExample(sample: string) {
    queryText = sample;
    void search();
  }

  async function search(event?: SubmitEvent) {
    event?.preventDefault();
    const q = queryText.trim();
    if (!q) {
      error = 'Masukkan kata kunci pencarian.';
      return;
    }

    loading = true;
    clearResults();

    const params = new URLSearchParams();
    if (engine === 'dictionary') {
      params.set('word', q);
    } else {
      params.set('q', q);
      params.set('limit', String(limit));
    }
    if (engine === 'wikipedia') params.set('lang', wikiLang);
    if (engine === 'github') params.set('sort', ghSort);
    if (engine === 'music') params.set('media', musicMedia);

    const endpoint = `/api/search/${engine}?${params.toString()}`;
    lastUrl = endpoint;

    try {
      const res = await apiFetch(endpoint, { timeoutMs: 12_000 });
      lastResponse = res;
      if (!isSuccessStatus(res.status)) {
        error = errorMessage(res);
        return;
      }
      const json = parseJson(res.bodyText) as Envelope<unknown> | null;
      const data = json?.data;
      if (engine === 'wikipedia') wikiRes = data as WikipediaSearchResult;
      else if (engine === 'github') ghRes = data as GitHubSearchResult;
      else if (engine === 'crates') cratesRes = data as CratesSearchResult;
      else if (engine === 'music') musicRes = data as MusicSearchResult;
      else if (engine === 'books') booksRes = data as BookSearchResult;
      else dictRes = data as DictionaryResult;
    } catch (err) {
      error = err instanceof NetworkError ? err.message : 'Pencarian gagal.';
    } finally {
      loading = false;
    }
  }
</script>

<div class="studio-card">
  <div class="studio-head">
    <div>
      <h3>Multi-Source Search Engine</h3>
      <p class="hint">
        Cari artikel Wikipedia multibahasa, repositori GitHub, library Rust di crates.io, lagu &
        preview audio, buku OpenLibrary, serta kamus definisi & pelafalan bahasa Inggris.
      </p>
    </div>
  </div>

  <div class="pill-tabs" role="tablist" aria-label="Sumber pencarian">
    {#each Object.entries(ENGINES) as [id, meta] (id)}
      <button
        type="button"
        role="tab"
        aria-selected={engine === id}
        class="pill-tab"
        class:active={engine === id}
        onclick={() => switchEngine(id as Engine)}
      >
        {meta.label}
      </button>
    {/each}
  </div>

  <form class="search-form" onsubmit={search}>
    <div class="field search-main">
      <label for="search-q">{engine === 'dictionary' ? 'Kata (EN)' : 'Kata Kunci'}</label>
      <input
        id="search-q"
        class="input"
        type="search"
        bind:value={queryText}
        placeholder={ENGINES[engine].placeholder}
        autocomplete="off"
      />
    </div>

    {#if engine === 'wikipedia'}
      <div class="field search-opt">
        <label for="search-wiki-lang">Bahasa</label>
        <select id="search-wiki-lang" class="input" bind:value={wikiLang}>
          <option value="id">Indonesia (id)</option>
          <option value="en">English (en)</option>
          <option value="ms">Melayu (ms)</option>
          <option value="ja">Jepang (ja)</option>
          <option value="es">Spanyol (es)</option>
          <option value="fr">Prancis (fr)</option>
          <option value="de">Jerman (de)</option>
        </select>
      </div>
    {:else if engine === 'github'}
      <div class="field search-opt">
        <label for="search-gh-sort">Urutkan</label>
        <select id="search-gh-sort" class="input" bind:value={ghSort}>
          <option value="stars">Bintang terbanyak</option>
          <option value="best-match">Relevansi</option>
          <option value="forks">Forks terbanyak</option>
          <option value="updated">Terbaru diperbarui</option>
        </select>
      </div>
    {:else if engine === 'music'}
      <div class="field search-opt">
        <label for="search-music-media">Tipe Media</label>
        <select id="search-music-media" class="input" bind:value={musicMedia}>
          <option value="music">Musik</option>
          <option value="podcast">Podcast</option>
          <option value="musicVideo">Music Video</option>
          <option value="audiobook">Audiobook</option>
        </select>
      </div>
    {/if}

    {#if engine !== 'dictionary'}
      <div class="field search-limit">
        <label for="search-limit">Limit</label>
        <select id="search-limit" class="input" bind:value={limit}>
          <option value={5}>5</option>
          <option value={8}>8</option>
          <option value={12}>12</option>
          <option value={20}>20</option>
        </select>
      </div>
    {/if}

    <div class="search-submit">
      <button type="submit" class="btn btn-primary" disabled={loading}>
        {loading ? 'Mencari...' : 'Cari'}
      </button>
    </div>
  </form>

  <div class="quick-chips">
    <span class="hint">Contoh:</span>
    {#each ENGINES[engine].examples as ex (ex)}
      <button type="button" class="quick-chip" onclick={() => tryExample(ex)}>
        {ex}
      </button>
    {/each}
  </div>

  {#if error}
    <div class="notice notice-error" role="alert">{error}</div>
  {/if}

  {#if wikiRes}
    <p class="hint">
      Ditemukan {formatCompactNumber(wikiRes.total_hits)} hasil untuk <strong>"{wikiRes.query}"</strong>
      (Wikipedia {wikiRes.lang}).
    </p>
    <div class="cards-grid">
      {#each wikiRes.items as item (item.page_id)}
        <article class="subcard result-card">
          <h4>
            <a href={item.url} target="_blank" rel="noopener noreferrer">{item.title}</a>
          </h4>
          <p class="snippet">{item.snippet || 'Tidak ada cuplikan.'}</p>
          <div class="card-foot">
            <span class="tag">{formatCompactNumber(item.word_count)} kata</span>
            <a class="btn btn-small" href={item.url} target="_blank" rel="noopener noreferrer">
              Baca Artikel
            </a>
          </div>
        </article>
      {/each}
    </div>
  {/if}

  {#if ghRes}
    <p class="hint">
      Menampilkan {ghRes.items.length} dari {formatCompactNumber(ghRes.total_count)} repositori GitHub.
    </p>
    <div class="cards-grid">
      {#each ghRes.items as repo (repo.full_name)}
        <article class="subcard result-card">
          <div class="repo-head">
            {#if repo.owner_avatar}
              <img class="avatar" src={repo.owner_avatar} alt={repo.owner_login ?? ''} loading="lazy" />
            {/if}
            <h4>
              <a href={repo.html_url} target="_blank" rel="noopener noreferrer">{repo.full_name}</a>
            </h4>
          </div>
          <p class="snippet">{repo.description ?? 'Tanpa deskripsi.'}</p>
          <div class="card-foot">
            {#if repo.language}<span class="tag">{repo.language}</span>{/if}
            <span class="tag">★ {formatCompactNumber(repo.stars)}</span>
            <span class="tag">⑂ {formatCompactNumber(repo.forks)}</span>
            {#if repo.license}<span class="tag">{repo.license}</span>{/if}
          </div>
        </article>
      {/each}
    </div>
  {/if}

  {#if cratesRes}
    <p class="hint">
      Menampilkan {cratesRes.crates.length} dari {formatCompactNumber(cratesRes.total)} crate di crates.io.
    </p>
    <div class="cards-grid">
      {#each cratesRes.crates as crate (crate.name)}
        <article class="subcard result-card">
          <div class="badges-row">
            <h4>
              <a href={crate.crates_io_url} target="_blank" rel="noopener noreferrer">{crate.name}</a>
            </h4>
            <span class="tag mono">v{crate.max_version}</span>
          </div>
          <p class="snippet">{crate.description ?? 'Tanpa deskripsi.'}</p>
          <div class="card-foot">
            <span class="tag">↓ {formatCompactNumber(crate.downloads)}</span>
            {#if crate.documentation}
              <a class="btn btn-small" href={crate.documentation} target="_blank" rel="noopener noreferrer">
                Docs
              </a>
            {/if}
            {#if crate.repository}
              <a class="btn btn-small" href={crate.repository} target="_blank" rel="noopener noreferrer">
                Repo
              </a>
            {/if}
          </div>
        </article>
      {/each}
    </div>
  {/if}

  {#if musicRes}
    <p class="hint">Menampilkan {musicRes.total} hasil {musicRes.media}.</p>
    <div class="cards-grid">
      {#each musicRes.results as track, idx (`${track.track_name}:${idx}`)}
        <article class="subcard result-card">
          <div class="music-head">
            {#if track.artwork_url}
              <img class="artwork" src={track.artwork_url} alt={track.track_name} loading="lazy" />
            {/if}
            <div>
              <h4>{track.track_name}</h4>
              <p class="hint">{track.artist_name}</p>
              {#if track.collection_name}
                <p class="hint">{track.collection_name}</p>
              {/if}
            </div>
          </div>
          {#if track.preview_url}
            <audio class="audio-player" controls preload="none" src={track.preview_url}></audio>
          {/if}
          <div class="card-foot">
            {#if track.genre}<span class="tag">{track.genre}</span>{/if}
            {#if track.duration_ms}
              <span class="tag">{formatDuration(track.duration_ms)}</span>
            {/if}
            {#if track.track_view_url}
              <a class="btn btn-small" href={track.track_view_url} target="_blank" rel="noopener noreferrer">
                Apple Music
              </a>
            {/if}
          </div>
        </article>
      {/each}
    </div>
  {/if}

  {#if booksRes}
    <p class="hint">
      Ditemukan {formatCompactNumber(booksRes.num_found)} buku di OpenLibrary.
    </p>
    <div class="cards-grid">
      {#each booksRes.books as book (book.url + book.title)}
        <article class="subcard result-card">
          <div class="music-head">
            {#if book.cover_url}
              <img class="book-cover" src={book.cover_url} alt={book.title} loading="lazy" />
            {/if}
            <div>
              <h4>
                <a href={book.url} target="_blank" rel="noopener noreferrer">{book.title}</a>
              </h4>
              <p class="hint">
                {book.authors.length > 0 ? book.authors.join(', ') : 'Penulis tidak diketahui'}
              </p>
              {#if book.first_publish_year}
                <p class="hint">Terbit: {book.first_publish_year}</p>
              {/if}
            </div>
          </div>
          <div class="card-foot">
            {#if book.isbn}<span class="tag mono">ISBN {book.isbn}</span>{/if}
            {#if book.edition_count}<span class="tag">{book.edition_count} edisi</span>{/if}
          </div>
        </article>
      {/each}
    </div>
  {/if}

  {#if dictRes}
    <div class="subcard dict-card">
      <div class="badges-row">
        <h4>{dictRes.word}</h4>
        {#if dictRes.phonetic}<span class="tag mono">{dictRes.phonetic}</span>{/if}
      </div>
      {#if dictRes.audio_url}
        <audio class="audio-player" controls preload="none" src={dictRes.audio_url}></audio>
      {/if}
      {#each dictRes.meanings as meaning (meaning.part_of_speech)}
        <div class="meaning-block">
          <span class="cat-badge cat-search">{meaning.part_of_speech}</span>
          <ol class="def-list">
            {#each meaning.definitions as def (def.definition)}
              <li>
                <p>{def.definition}</p>
                {#if def.example}
                  <p class="hint">"{def.example}"</p>
                {/if}
              </li>
            {/each}
          </ol>
          {#if meaning.synonyms.length > 0}
            <p class="hint">Sinonim: {meaning.synonyms.join(', ')}</p>
          {/if}
        </div>
      {/each}
    </div>
  {/if}

  {#if lastResponse}
    <ApiInspector method="GET" url={lastUrl} response={lastResponse} />
  {/if}
</div>

<style>
  .studio-card {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .studio-head h3 {
    font-size: 1.2rem;
  }

  .search-form {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: end;
  }

  .search-main {
    flex: 1 1 280px;
  }

  .search-opt {
    flex: 0 1 180px;
  }

  .search-limit {
    flex: 0 1 92px;
  }

  .search-submit {
    flex: none;
  }

  .cards-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(290px, 100%), 1fr));
    gap: 14px;
  }

  .result-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    justify-content: space-between;
  }

  .result-card h4 {
    font-size: 1rem;
    overflow-wrap: anywhere;
  }

  .snippet {
    font-size: 0.9rem;
    color: var(--muted);
    line-height: 1.5;
  }

  .card-foot,
  .badges-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }

  .repo-head,
  .music-head {
    display: flex;
    gap: 12px;
    align-items: center;
  }

  .avatar {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    flex: none;
    border: 1px solid var(--border);
  }

  .artwork {
    width: 68px;
    height: 68px;
    border-radius: 10px;
    object-fit: cover;
    flex: none;
    border: 1px solid var(--border);
  }

  .book-cover {
    width: 56px;
    height: 80px;
    border-radius: 6px;
    object-fit: cover;
    flex: none;
    border: 1px solid var(--border);
  }

  .audio-player {
    width: 100%;
    height: 36px;
  }

  .dict-card {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .meaning-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 10px;
    border-top: 1px solid var(--border);
  }

  .def-list {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
</style>
