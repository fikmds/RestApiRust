<script lang="ts">
  import {
    apiFetch,
    errorMessage,
    isSuccessStatus,
    NetworkError,
    parseJson,
    type ApiResponse,
  } from '../api';
  import { copyText, formatBytes, formatCompactNumber, formatSeconds } from '../format';
  import type {
    Envelope,
    ExtractResult,
    ProbeResult,
    TikTokResult,
    YouTubeResult,
  } from '../types';
  import ApiInspector from './ApiInspector.svelte';

  type Mode = 'tiktok' | 'youtube' | 'extract' | 'probe';

  let mode = $state<Mode>('tiktok');
  let urlInput = $state('');
  let hd = $state(true);
  let maxLinks = $state(25);

  let loading = $state(false);
  let error = $state('');
  let lastUrl = $state('');
  let lastResponse = $state<ApiResponse | null>(null);
  let copyNote = $state('');

  let tiktokData = $state<TikTokResult | null>(null);
  let youtubeData = $state<YouTubeResult | null>(null);
  let extractData = $state<ExtractResult | null>(null);
  let probeData = $state<ProbeResult | null>(null);

  const MODE_META: Record<
    Mode,
    { label: string; placeholder: string; examples: { label: string; url: string }[] }
  > = {
    tiktok: {
      label: 'TikTok (No WM)',
      placeholder: 'https://www.tiktok.com/@user/video/6718335390845095173',
      examples: [
        {
          label: 'Contoh Video TikTok',
          url: 'https://www.tiktok.com/@scout2015/video/6718335390845095173',
        },
      ],
    },
    youtube: {
      label: 'YouTube Info',
      placeholder: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
      examples: [
        {
          label: 'Rick Astley (Official)',
          url: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
        },
        {
          label: 'RustConf / youtu.be',
          url: 'https://youtu.be/BrnqT0hD2b8',
        },
      ],
    },
    extract: {
      label: 'Universal URL Extract',
      placeholder: 'https://id.wikipedia.org/wiki/Kopi',
      examples: [
        { label: 'Wikipedia Kopi', url: 'https://id.wikipedia.org/wiki/Kopi' },
        { label: 'Rust Lang', url: 'https://www.rust-lang.org/' },
      ],
    },
    probe: {
      label: 'File & Header Probe',
      placeholder: 'https://www.rust-lang.org/static/images/rust-logo-blk.svg',
      examples: [
        {
          label: 'Rust Logo SVG',
          url: 'https://www.rust-lang.org/static/images/rust-logo-blk.svg',
        },
        { label: 'Wikipedia Page', url: 'https://id.wikipedia.org/wiki/Indonesia' },
      ],
    },
  };

  function switchMode(next: Mode) {
    mode = next;
    error = '';
    copyNote = '';
    tiktokData = null;
    youtubeData = null;
    extractData = null;
    probeData = null;
    lastResponse = null;
  }

  function applyExample(url: string) {
    urlInput = url;
    void submit();
  }

  async function copyLink(url: string) {
    copyNote = (await copyText(url)) ? 'Tautan tersalin ke clipboard.' : 'Gagal menyalin.';
  }

  async function submit(event?: SubmitEvent) {
    event?.preventDefault();
    const target = urlInput.trim();
    if (!target) {
      error = 'Masukkan URL target terlebih dahulu.';
      return;
    }

    loading = true;
    error = '';
    copyNote = '';
    tiktokData = null;
    youtubeData = null;
    extractData = null;
    probeData = null;
    lastResponse = null;

    const params = new URLSearchParams();
    params.set('url', target);
    if (mode === 'tiktok') params.set('hd', String(hd));
    if (mode === 'extract') params.set('max_links', String(maxLinks));

    const endpoint = `/api/downloader/${mode}?${params.toString()}`;
    lastUrl = endpoint;

    try {
      const res = await apiFetch(endpoint, { timeoutMs: 12_000 });
      lastResponse = res;
      if (!isSuccessStatus(res.status)) {
        error = errorMessage(res);
        return;
      }
      if (mode === 'tiktok') {
        tiktokData = (parseJson(res.bodyText) as Envelope<TikTokResult>)?.data ?? null;
      } else if (mode === 'youtube') {
        youtubeData = (parseJson(res.bodyText) as Envelope<YouTubeResult>)?.data ?? null;
      } else if (mode === 'extract') {
        extractData = (parseJson(res.bodyText) as Envelope<ExtractResult>)?.data ?? null;
      } else {
        probeData = (parseJson(res.bodyText) as Envelope<ProbeResult>)?.data ?? null;
      }
    } catch (err) {
      error = err instanceof NetworkError ? err.message : 'Gagal memproses URL.';
    } finally {
      loading = false;
    }
  }
</script>

<div class="studio-card">
  <div class="studio-head">
    <div>
      <h3>Media & URL Downloader</h3>
      <p class="hint">
        Ekstrak video/audio TikTok tanpa watermark, metadata & thumbnail YouTube, media OpenGraph
        dari halaman web apa pun, atau inspeksi ukuran & header file langsung (proteksi anti-SSRF aktif).
      </p>
    </div>
  </div>

  <div class="pill-tabs" role="tablist" aria-label="Mode downloader">
    {#each Object.entries(MODE_META) as [id, meta] (id)}
      <button
        type="button"
        role="tab"
        aria-selected={mode === id}
        class="pill-tab"
        class:active={mode === id}
        onclick={() => switchMode(id as Mode)}
      >
        {meta.label}
      </button>
    {/each}
  </div>

  <form class="dl-form" onsubmit={submit}>
    <div class="field dl-url-field">
      <label for="dl-url">URL Target</label>
      <input
        id="dl-url"
        class="input"
        type="url"
        bind:value={urlInput}
        placeholder={MODE_META[mode].placeholder}
        autocomplete="off"
      />
    </div>

    {#if mode === 'tiktok'}
      <div class="field dl-opt-field">
        <label for="dl-hd">Kualitas HD</label>
        <select id="dl-hd" class="input" bind:value={hd}>
          <option value={true}>Prioritas HD</option>
          <option value={false}>Standar</option>
        </select>
      </div>
    {:else if mode === 'extract'}
      <div class="field dl-opt-field">
        <label for="dl-max">Maks Link / Tipe</label>
        <input
          id="dl-max"
          class="input"
          type="number"
          min="1"
          max="100"
          bind:value={maxLinks}
        />
      </div>
    {/if}

    <div class="dl-submit">
      <button type="submit" class="btn btn-primary" disabled={loading}>
        {loading ? 'Memproses...' : 'Ekstrak Sekarang'}
      </button>
    </div>
  </form>

  <div class="quick-chips">
    <span class="hint">Coba cepat:</span>
    {#each MODE_META[mode].examples as ex (ex.url)}
      <button type="button" class="quick-chip" onclick={() => applyExample(ex.url)}>
        {ex.label}
      </button>
    {/each}
  </div>

  {#if copyNote}
    <p class="notice notice-ok" aria-live="polite">{copyNote}</p>
  {/if}

  {#if error}
    <div class="notice notice-error" role="alert">
      <strong>Gagal mengekstrak:</strong> {error}
    </div>
  {/if}

  {#if tiktokData}
    <div class="result-grid">
      {#if tiktokData.cover}
        <img
          class="cover-thumb"
          src={tiktokData.cover}
          alt={tiktokData.title || 'Cover TikTok'}
          loading="lazy"
        />
      {/if}
      <div class="result-body">
        <div class="badges-row">
          <span class="cat-badge cat-downloader">TikTok</span>
          <span class="tag">{tiktokData.source}</span>
          {#if tiktokData.duration_secs}
            <span class="tag">{formatSeconds(tiktokData.duration_secs)}</span>
          {/if}
          {#if tiktokData.region}
            <span class="tag">{tiktokData.region}</span>
          {/if}
        </div>
        <h4>{tiktokData.title || 'Tanpa judul'}</h4>
        {#if tiktokData.author.nickname || tiktokData.author.unique_id}
          <p class="hint">
            Oleh <strong>{tiktokData.author.nickname ?? '-'}</strong>
            {#if tiktokData.author.unique_id}
              (@{tiktokData.author.unique_id})
            {/if}
          </p>
        {/if}

        {#if tiktokData.stats}
          <div class="stats-row">
            <span class="stat-pill">Putar: {formatCompactNumber(tiktokData.stats.plays)}</span>
            <span class="stat-pill">Suka: {formatCompactNumber(tiktokData.stats.likes)}</span>
            <span class="stat-pill">Komentar: {formatCompactNumber(tiktokData.stats.comments)}</span>
            <span class="stat-pill">Bagikan: {formatCompactNumber(tiktokData.stats.shares)}</span>
          </div>
        {/if}

        {#if tiktokData.note}
          <p class="notice notice-warn">{tiktokData.note}</p>
        {/if}

        <div class="download-actions">
          {#if tiktokData.media.video_no_watermark}
            <a
              class="btn btn-primary btn-small"
              href={tiktokData.media.video_no_watermark}
              target="_blank"
              rel="noopener noreferrer"
            >
              Unduh Video (No Watermark)
            </a>
          {/if}
          {#if tiktokData.media.video_hd}
            <a
              class="btn btn-small"
              href={tiktokData.media.video_hd}
              target="_blank"
              rel="noopener noreferrer"
            >
              Video HD
            </a>
          {/if}
          {#if tiktokData.media.audio_mp3}
            <a
              class="btn btn-small"
              href={tiktokData.media.audio_mp3}
              target="_blank"
              rel="noopener noreferrer"
            >
              Audio MP3
            </a>
          {/if}
          {#if tiktokData.media.video_no_watermark}
            <button
              type="button"
              class="btn btn-small"
              onclick={() => copyLink(tiktokData?.media.video_no_watermark ?? '')}
            >
              Salin Link Video
            </button>
          {/if}
        </div>
      </div>
    </div>
  {/if}

  {#if youtubeData}
    <div class="result-grid">
      <img
        class="yt-thumb"
        src={youtubeData.thumbnails.hq}
        alt={youtubeData.title}
        loading="lazy"
      />
      <div class="result-body">
        <div class="badges-row">
          <span class="cat-badge cat-items">YouTube</span>
          <span class="tag mono">{youtubeData.video_id}</span>
          {#if youtubeData.duration_secs}
            <span class="tag">{formatSeconds(youtubeData.duration_secs)}</span>
          {/if}
          {#if youtubeData.view_count}
            <span class="tag">{formatCompactNumber(youtubeData.view_count)} views</span>
          {/if}
        </div>
        <h4>{youtubeData.title}</h4>
        <p class="hint">
          Channel:
          {#if youtubeData.channel_url}
            <a href={youtubeData.channel_url} target="_blank" rel="noopener noreferrer">
              {youtubeData.channel}
            </a>
          {:else}
            {youtubeData.channel}
          {/if}
        </p>

        {#if youtubeData.short_description}
          <p class="desc-clamp">{youtubeData.short_description}</p>
        {/if}

        <div class="download-actions">
          <a
            class="btn btn-primary btn-small"
            href={youtubeData.thumbnails.maxres}
            target="_blank"
            rel="noopener noreferrer"
          >
            Thumbnail MaxRes
          </a>
          <a
            class="btn btn-small"
            href={youtubeData.thumbnails.hq}
            target="_blank"
            rel="noopener noreferrer"
          >
            Thumbnail HQ
          </a>
          <a
            class="btn btn-small"
            href={youtubeData.watch_url}
            target="_blank"
            rel="noopener noreferrer"
          >
            Buka di YouTube
          </a>
        </div>

        {#if youtubeData.direct_formats.length > 0}
          <div class="formats-list">
            <p class="hint"><strong>Format Stream Langsung:</strong></p>
            <div class="download-actions">
              {#each youtubeData.direct_formats.slice(0, 6) as fmt (fmt.itag)}
                <a
                  class="btn btn-small"
                  href={fmt.url}
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  {fmt.quality_label ?? `itag ${fmt.itag}`}
                </a>
              {/each}
            </div>
          </div>
        {:else if youtubeData.note}
          <p class="notice notice-warn">{youtubeData.note}</p>
        {/if}
      </div>
    </div>
  {/if}

  {#if extractData}
    <div class="subcard extract-card">
      <div class="badges-row">
        <span class="cat-badge cat-downloader">{extractData.kind}</span>
        <span class="tag">HTTP {extractData.status}</span>
        {#if extractData.content_type}
          <span class="tag mono">{extractData.content_type}</span>
        {/if}
        {#if extractData.content_length !== null}
          <span class="tag">{formatBytes(extractData.content_length)}</span>
        {/if}
      </div>

      {#if extractData.title}
        <h4>{extractData.title}</h4>
      {/if}
      {#if extractData.description}
        <p class="hint">{extractData.description}</p>
      {/if}
      <p class="hint mono">{extractData.final_url}</p>

      {#if extractData.kind === 'direct_file'}
        <div class="download-actions">
          <a
            class="btn btn-primary btn-small"
            href={extractData.final_url}
            target="_blank"
            rel="noopener noreferrer"
          >
            Buka / Unduh File ({extractData.filename ?? 'file'})
          </a>
          <button
            type="button"
            class="btn btn-small"
            onclick={() => copyLink(extractData?.final_url ?? '')}
          >
            Salin URL
          </button>
        </div>
      {:else}
        <div class="media-summary">
          <span class="stat-pill">Video: {extractData.media.videos.length}</span>
          <span class="stat-pill">Audio: {extractData.media.audios.length}</span>
          <span class="stat-pill">Gambar: {extractData.media.images.length}</span>
          <span class="stat-pill">File Tautan: {extractData.media.files.length}</span>
        </div>

        {#if extractData.media.files.length > 0}
          <div class="link-group">
            <h5>File Terdeteksi</h5>
            <ul class="media-links">
              {#each extractData.media.files as f (f.url)}
                <li>
                  <span class="tag mono">.{f.extension}</span>
                  <a href={f.url} target="_blank" rel="noopener noreferrer">
                    {f.label || f.url}
                  </a>
                </li>
              {/each}
            </ul>
          </div>
        {/if}

        {#if extractData.media.videos.length > 0}
          <div class="link-group">
            <h5>Video URL</h5>
            <ul class="media-links">
              {#each extractData.media.videos as v (v)}
                <li><a href={v} target="_blank" rel="noopener noreferrer">{v}</a></li>
              {/each}
            </ul>
          </div>
        {/if}

        {#if extractData.media.images.length > 0}
          <div class="link-group">
            <h5>Gambar ({extractData.media.images.length})</h5>
            <div class="img-strip">
              {#each extractData.media.images.slice(0, 8) as img (img)}
                <a href={img} target="_blank" rel="noopener noreferrer" class="mini-img-link">
                  <img src={img} alt="Extracted media" loading="lazy" />
                </a>
              {/each}
            </div>
          </div>
        {/if}
      {/if}
    </div>
  {/if}

  {#if probeData}
    <div class="subcard probe-card">
      <div class="badges-row">
        <span class="cat-badge cat-downloader">Probe Result</span>
        <span class="tag">HTTP {probeData.status}</span>
        {#if probeData.accept_ranges}
          <span class="tag">Range: {probeData.accept_ranges}</span>
        {/if}
      </div>
      <dl class="kv-grid">
        <div><dt>Final URL</dt><dd class="mono">{probeData.final_url}</dd></div>
        <div><dt>MIME Type</dt><dd class="mono">{probeData.content_type ?? '-'}</dd></div>
        <div>
          <dt>Ukuran</dt>
          <dd>
            {probeData.content_length !== null ? formatBytes(probeData.content_length) : 'Tidak diketahui'}
          </dd>
        </div>
        <div><dt>Filename</dt><dd class="mono">{probeData.filename ?? '-'}</dd></div>
        <div><dt>ETag</dt><dd class="mono">{probeData.etag ?? '-'}</dd></div>
        <div><dt>Redirect Hops</dt><dd>{probeData.redirects.length}</dd></div>
      </dl>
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

  .dl-form {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: end;
  }

  .dl-url-field {
    flex: 1 1 320px;
  }

  .dl-opt-field {
    flex: 0 1 160px;
  }

  .dl-submit {
    flex: none;
  }

  .result-grid {
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr);
    gap: 18px;
    padding: 16px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface-muted);
  }

  @media (max-width: 680px) {
    .result-grid {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  .cover-thumb,
  .yt-thumb {
    width: 100%;
    border-radius: 10px;
    object-fit: cover;
    border: 1px solid var(--border);
    background: var(--surface);
  }

  .cover-thumb {
    aspect-ratio: 3 / 4;
    max-height: 260px;
  }

  .yt-thumb {
    aspect-ratio: 16 / 9;
  }

  .result-body {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }

  .badges-row,
  .stats-row,
  .download-actions,
  .media-summary {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }

  .stat-pill {
    font-size: 0.82rem;
    font-weight: 600;
    padding: 4px 10px;
    border-radius: 8px;
    background: var(--surface);
    border: 1px solid var(--border);
  }

  .desc-clamp {
    font-size: 0.9rem;
    color: var(--muted);
    display: -webkit-box;
    line-clamp: 3;
    -webkit-line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .extract-card,
  .probe-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .link-group h5 {
    margin: 0 0 6px;
    font-size: 0.9rem;
  }

  .media-links {
    margin: 0;
    padding-left: 18px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 0.88rem;
  }

  .media-links li {
    overflow-wrap: anywhere;
  }

  .img-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .mini-img-link img {
    width: 72px;
    height: 72px;
    object-fit: cover;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
  }

  .kv-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 12px;
    margin: 0;
  }

  .kv-grid dt {
    color: var(--muted);
    font-size: 0.8rem;
  }

  .kv-grid dd {
    margin: 2px 0 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
</style>
