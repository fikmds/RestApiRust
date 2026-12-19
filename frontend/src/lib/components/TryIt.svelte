<script lang="ts">
  import {
    apiFetch,
    fieldErrors,
    isSuccessStatus,
    NetworkError,
    parseJson,
    rateLimitInfo,
    type ApiResponse,
  } from '../api';
  import { copyText, formatBytes, formatDuration, formatParamValue } from '../format';
  import type { EndpointMeta, ParamDef, ParamLocation } from '../types';
  import MethodChip from './MethodChip.svelte';

  let {
    endpoint,
    onMutated,
  }: { endpoint: EndpointMeta; onMutated: () => void } = $props();

  const LOCATIONS: { id: ParamLocation; label: string }[] = [
    { id: 'path', label: 'Path' },
    { id: 'query', label: 'Query' },
    { id: 'header', label: 'Header' },
    { id: 'body', label: 'Body JSON' },
  ];

  // Header yang boleh diisi dari dashboard. Authorization/Cookie dan header
  // lain tidak pernah dikirim dari sini.
  const ALLOWED_HEADERS = new Set(['x-request-id']);

  function keyOf(param: ParamDef): string {
    return `${param.location}:${param.name}`;
  }

  function isHeaderBlocked(param: ParamDef): boolean {
    return (
      param.location === 'header' &&
      !ALLOWED_HEADERS.has(param.name.toLowerCase())
    );
  }

  function initialValue(param: ParamDef): string {
    if (isHeaderBlocked(param)) return '';
    // Path dan body diisi contoh supaya siap kirim. Query dan header hanya
    // diisi default; contohnya tampil sebagai placeholder supaya filter
    // contoh tidak diam-diam ikut terkirim.
    if (param.location === 'path' || param.location === 'body') {
      return formatParamValue(param.default ?? param.example);
    }
    return formatParamValue(param.default);
  }

  // Komponen ini di-key per endpoint oleh parent, jadi state awal selalu
  // milik endpoint yang sedang dibuka.
  // svelte-ignore state_referenced_locally
  let values = $state<Record<string, string>>(
    Object.fromEntries(endpoint.params.map((p) => [keyOf(p), initialValue(p)])),
  );
  let errors = $state<Record<string, string>>({});
  let sending = $state(false);
  let confirmPending = $state(false);
  let response = $state<ApiResponse | null>(null);
  let networkError = $state<string | null>(null);
  let showHeaders = $state(false);
  let bodyMode = $state<'pretty' | 'raw'>('pretty');
  let copyNote = $state('');

  const needsConfirm = $derived(
    endpoint.method === 'DELETE' || endpoint.method === 'PUT',
  );
  const isTrace = $derived(endpoint.method === 'TRACE');

  interface BuiltRequest {
    url: string;
    headers: Record<string, string>;
    bodyText: string | undefined;
    bodyObject: Record<string, unknown> | null;
  }

  function convert(param: ParamDef, raw: string): unknown {
    switch (param.type) {
      case 'integer':
        return Number.parseInt(raw, 10);
      case 'number':
        return Number(raw);
      case 'boolean':
        return raw === 'true';
      case 'array':
      case 'object':
        return JSON.parse(raw) as unknown;
      default:
        return raw;
    }
  }

  function validateParam(param: ParamDef, raw: string): string | null {
    if (isHeaderBlocked(param)) return null;
    const value = raw.trim();
    if (!value) {
      return param.required ? `Parameter ${param.name} wajib diisi.` : null;
    }
    if (param.type === 'integer' && !/^-?\d+$/.test(value)) {
      return `${param.name} harus bilangan bulat.`;
    }
    if (param.type === 'number' && !Number.isFinite(Number(value))) {
      return `${param.name} harus angka.`;
    }
    if (param.type === 'boolean' && value !== 'true' && value !== 'false') {
      return `${param.name} harus true atau false.`;
    }
    if (param.type === 'array' || param.type === 'object') {
      let parsed: unknown;
      try {
        parsed = JSON.parse(value) as unknown;
      } catch {
        return `${param.name} harus JSON yang valid.`;
      }
      if (param.type === 'array' && !Array.isArray(parsed)) {
        return `${param.name} harus array JSON, misalnya ["kopi"].`;
      }
      if (
        param.type === 'object' &&
        (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed))
      ) {
        return `${param.name} harus object JSON.`;
      }
    }
    return null;
  }

  /** Bangun request dari nilai form; null bila ada field tidak valid. */
  function build(collectErrors: boolean): BuiltRequest | null {
    const nextErrors: Record<string, string> = {};
    let path = endpoint.path;
    const query = new URLSearchParams();
    const headers: Record<string, string> = {};
    const bodyObject: Record<string, unknown> = {};
    let hasBody = false;

    for (const param of endpoint.params) {
      const raw = values[keyOf(param)] ?? '';
      const problem = validateParam(param, raw);
      if (problem) {
        nextErrors[keyOf(param)] = problem;
        continue;
      }
      const value = raw.trim();
      if (!value || isHeaderBlocked(param)) continue;
      if (param.location === 'path') {
        path = path.replace(
          `{${param.name}}`,
          encodeURIComponent(value),
        );
        path = path.replace(
          `{*${param.name}}`,
          value.split('/').map(encodeURIComponent).join('/'),
        );
      } else if (param.location === 'query') {
        query.set(param.name, String(convert(param, value)));
      } else if (param.location === 'header') {
        headers[param.name.toLowerCase()] = value;
      } else {
        bodyObject[param.name] = convert(param, value);
        hasBody = true;
      }
    }

    if (collectErrors) errors = nextErrors;
    if (Object.keys(nextErrors).length > 0) {
      if (collectErrors) {
        const first = Object.keys(nextErrors)[0];
        const param = endpoint.params.find((p) => keyOf(p) === first);
        if (param) document.getElementById(inputId(param))?.focus();
      }
      return null;
    }

    const queryText = query.toString();
    const url = queryText ? `${path}?${queryText}` : path;
    if (hasBody) headers['content-type'] = 'application/json';
    return {
      url,
      headers,
      bodyText: hasBody ? JSON.stringify(bodyObject) : undefined,
      bodyObject: hasBody ? bodyObject : null,
    };
  }

  // Preview mengikuti form; field belum valid ditandai, bukan disembunyikan.
  let preview = $derived.by(() => {
    const built = build(false);
    if (!built) return null;
    return built;
  });

  function shellQuote(text: string): string {
    return `'${text.replaceAll("'", "'\\''")}'`;
  }

  function curlCommand(built: BuiltRequest): string {
    const parts = [
      `curl -X ${endpoint.method} ${shellQuote(`${window.location.origin}${built.url}`)}`,
    ];
    for (const [name, value] of Object.entries(built.headers)) {
      parts.push(`-H ${shellQuote(`${name}: ${value}`)}`);
    }
    if (built.bodyText) parts.push(`-d ${shellQuote(built.bodyText)}`);
    return parts.join(' \\\n  ');
  }

  async function copyCurl() {
    const built = build(true);
    if (!built) {
      copyNote = 'Perbaiki field yang ditandai dulu.';
      return;
    }
    copyNote = (await copyText(curlCommand(built)))
      ? 'Perintah curl tersalin.'
      : 'Gagal menyalin. Salin manual dari preview.';
  }

  async function copyResponseBody() {
    if (!response) return;
    copyNote = (await copyText(response.bodyText))
      ? 'Body respons tersalin.'
      : 'Gagal menyalin body respons.';
  }

  async function send() {
    const built = build(true);
    if (!built) return;
    if (needsConfirm && !confirmPending) {
      confirmPending = true;
      return;
    }
    confirmPending = false;
    sending = true;
    response = null;
    networkError = null;
    copyNote = '';
    try {
      const result = await apiFetch(built.url, {
        method: endpoint.method,
        headers: built.headers,
        body: built.bodyText,
      });
      response = result;
      if (
        isSuccessStatus(result.status) &&
        ['POST', 'PUT', 'PATCH', 'DELETE'].includes(endpoint.method)
      ) {
        onMutated();
      }
    } catch (error) {
      networkError =
        error instanceof NetworkError
          ? error.message
          : 'Request gagal dikirim.';
    } finally {
      sending = false;
    }
  }

  function inputId(param: ParamDef): string {
    return `tryit-${param.location}-${param.name}`;
  }

  function placeholder(param: ParamDef): string {
    if (param.example !== undefined) {
      return `Contoh: ${formatParamValue(param.example)}`;
    }
    return '';
  }

  let responseFieldErrors = $derived(response ? fieldErrors(response) : []);
  let responseRateLimit = $derived(response ? rateLimitInfo(response) : null);

  let prettyBody = $derived.by(() => {
    if (!response) return '';
    const parsed = parseJson(response.bodyText);
    return parsed === null
      ? response.bodyText
      : JSON.stringify(parsed, null, 2);
  });
</script>

<div class="tryit">
  <h3>Coba endpoint ini</h3>

  {#if isTrace}
    <p class="notice notice-warn">
      Endpoint TRACE tetap terdaftar di katalog, tapi browser melarang
      pengiriman method TRACE dari JavaScript, jadi tombol Kirim nonaktif
      untuk endpoint ini. Gunakan tombol Salin curl untuk mencobanya dari
      terminal (proxy di depan server juga bisa menolak TRACE dengan 405
      sebelum request sampai ke API).
    </p>
  {/if}

  {#each LOCATIONS as location (location.id)}
    {@const params = endpoint.params.filter((p) => p.location === location.id)}
    {#if params.length > 0}
      <fieldset class="param-group">
        <legend>{location.label}</legend>
        {#if location.id === 'body'}
          <p class="hint">
            Kosongkan field opsional untuk tidak mengirimnya.
          </p>
        {/if}
        <div class="param-fields">
          {#each params as param (keyOf(param))}
            {@const blocked = isHeaderBlocked(param)}
            <div class="field">
              <label for={inputId(param)}>
                <span class="mono">{param.name}</span>
                <span class="param-meta">
                  {param.type}{param.required ? ', wajib' : ', opsional'}
                </span>
              </label>
              {#if param.type === 'boolean'}
                <select
                  id={inputId(param)}
                  class="input"
                  bind:value={values[keyOf(param)]}
                  disabled={blocked}
                  aria-invalid={errors[keyOf(param)] ? 'true' : undefined}
                  aria-describedby={errors[keyOf(param)]
                    ? `${inputId(param)}-error`
                    : undefined}
                >
                  <option value="">Tidak dikirim</option>
                  <option value="true">true</option>
                  <option value="false">false</option>
                </select>
              {:else if param.type === 'array' || param.type === 'object'}
                <textarea
                  id={inputId(param)}
                  class="input mono"
                  bind:value={values[keyOf(param)]}
                  placeholder={placeholder(param)}
                  disabled={blocked}
                  aria-invalid={errors[keyOf(param)] ? 'true' : undefined}
                  aria-describedby={errors[keyOf(param)]
                    ? `${inputId(param)}-error`
                    : undefined}
                  rows="2"
                ></textarea>
              {:else}
                <input
                  id={inputId(param)}
                  class="input"
                  type="text"
                  inputmode={param.type === 'integer' || param.type === 'number'
                    ? 'numeric'
                    : undefined}
                  bind:value={values[keyOf(param)]}
                  placeholder={placeholder(param)}
                  disabled={blocked}
                  aria-invalid={errors[keyOf(param)] ? 'true' : undefined}
                  aria-describedby={errors[keyOf(param)]
                    ? `${inputId(param)}-error`
                    : undefined}
                  autocomplete="off"
                />
              {/if}
              {#if blocked}
                <p class="hint">
                  Header ini tidak dikirim dari dashboard. Hanya x-request-id
                  yang boleh diisi; Authorization dan Cookie tidak pernah
                  dikirim dari sini.
                </p>
              {:else if param.description}
                <p class="hint">{param.description}</p>
              {/if}
              {#if errors[keyOf(param)]}
                <p class="error-text" id="{inputId(param)}-error">
                  {errors[keyOf(param)]}
                </p>
              {/if}
            </div>
          {/each}
        </div>
      </fieldset>
    {/if}
  {/each}

  <div class="preview" aria-label="Preview request">
    <p class="preview-title">Preview request</p>
    {#if preview}
      <pre class="code-block">{endpoint.method} {preview.url}{preview.bodyObject
          ? `\n\n${JSON.stringify(preview.bodyObject, null, 2)}`
          : ''}</pre>
    {:else}
      <p class="notice notice-error">
        Ada field yang belum valid. Perbaiki field yang ditandai untuk melihat
        preview.
      </p>
    {/if}
  </div>

  {#if confirmPending}
    <div class="notice notice-warn confirm-box" role="alert">
      <p>
        Kirim <strong>{endpoint.method} {preview?.url ?? endpoint.path}</strong>?
        {#if endpoint.method === 'DELETE'}
          Data yang dihapus tidak bisa dikembalikan.
        {:else}
          Isi lama akan diganti seluruhnya.
        {/if}
      </p>
      <div class="button-row">
        <button
          type="button"
          class="btn btn-danger btn-small"
          onclick={send}
          disabled={sending}
        >
          Ya, kirim {endpoint.method}
        </button>
        <button
          type="button"
          class="btn btn-small"
          onclick={() => (confirmPending = false)}
        >
          Batal
        </button>
      </div>
    </div>
  {/if}

  <div class="button-row">
    <button
      type="button"
      class="btn btn-primary"
      onclick={send}
      disabled={sending || isTrace}
    >
      {sending ? 'Mengirim...' : 'Kirim request'}
    </button>
    <button type="button" class="btn" onclick={copyCurl}>Salin curl</button>
    {#if copyNote}
      <span class="copy-note" aria-live="polite">{copyNote}</span>
    {/if}
  </div>

  {#if networkError}
    <div class="notice notice-error" role="alert">
      <p><strong>Request tidak sampai ke server.</strong> {networkError}</p>
      <p>Ini kegagalan jaringan atau timeout, bukan respons error dari API.</p>
    </div>
  {/if}

  {#if response}
    <div class="response" aria-live="polite">
      <div class="response-head">
        <MethodChip method={endpoint.method} />
        <p>
          <strong
            class={isSuccessStatus(response.status) ? 'status-ok' : 'status-bad'}
          >
            HTTP {response.status}
            {response.statusText}
          </strong>
          <span class="sep" aria-hidden="true">·</span>
          {formatDuration(response.durationMs)}
          <span class="sep" aria-hidden="true">·</span>
          {formatBytes(response.bytesRead)}
        </p>
      </div>

      {#if endpoint.method === 'HEAD'}
        <p class="hint">
          Respons HEAD memang tanpa body. Ukuran body GET bisa dilihat dari
          header content-length.
        </p>
      {:else if response.status === 204 || !response.bodyText}
        <p class="hint">Respons tanpa body.</p>
      {/if}
      {#if response.truncated}
        <p class="hint">
          Body dipotong pada batas baca {formatBytes(256 * 1024)}.
        </p>
      {/if}

      {#if responseRateLimit}
        <p class="hint">
          Rate limit:
          {#if responseRateLimit.remaining !== null && responseRateLimit.limit !== null}
            sisa {responseRateLimit.remaining} dari {responseRateLimit.limit}
            request
          {/if}
          {#if responseRateLimit.reset !== null}
            <span class="sep" aria-hidden="true">·</span>
            reset {new Date(
              Number(responseRateLimit.reset) * 1000,
            ).toLocaleTimeString('id-ID')}
          {/if}
          {#if responseRateLimit.retryAfter !== null}
            <span class="sep" aria-hidden="true">·</span>
            coba lagi dalam {responseRateLimit.retryAfter} detik
          {/if}
        </p>
      {/if}
      {#if responseFieldErrors.length > 0}
        <div class="notice notice-error">
          <p><strong>Validasi gagal per field:</strong></p>
          <ul class="field-error-list">
            {#each responseFieldErrors as entry (`${entry.field}:${entry.code}`)}
              <li>
                <span class="mono">{entry.field}</span>
                ({entry.code}): {entry.message}
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      <div class="button-row">
        <button
          type="button"
          class="btn btn-small"
          aria-expanded={showHeaders}
          onclick={() => (showHeaders = !showHeaders)}
        >
          {showHeaders ? 'Sembunyikan header' : 'Lihat header respons'}
        </button>
        {#if response.bodyText}
          <button
            type="button"
            class="btn btn-small"
            aria-pressed={bodyMode === 'pretty'}
            onclick={() => (bodyMode = 'pretty')}
          >
            Body rapi
          </button>
          <button
            type="button"
            class="btn btn-small"
            aria-pressed={bodyMode === 'raw'}
            onclick={() => (bodyMode = 'raw')}
          >
            Body mentah
          </button>
          <button type="button" class="btn btn-small" onclick={copyResponseBody}>
            Salin body
          </button>
        {/if}
      </div>

      {#if showHeaders}
        <pre class="code-block">{response.headers
            .map(([name, value]) => `${name}: ${value}`)
            .join('\n')}</pre>
      {/if}

      {#if response.bodyText}
        <pre class="code-block">{bodyMode === 'pretty'
            ? prettyBody
            : response.bodyText}</pre>
      {/if}
    </div>
  {/if}
</div>

<style>
  .tryit {
    display: flex;
    flex-direction: column;
    gap: 16px;
    margin-top: 20px;
    padding-top: 20px;
    border-top: 1px solid var(--border);
  }

  .param-group {
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 16px;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .param-group legend {
    font-weight: 700;
    padding-inline: 6px;
  }

  .param-fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(220px, 100%), 1fr));
    gap: 14px;
  }

  .param-meta {
    color: var(--muted);
    font-weight: 400;
    font-size: 0.85rem;
  }

  .hint {
    color: var(--muted);
    font-size: 0.88rem;
  }

  .preview-title {
    font-weight: 700;
    margin-bottom: 8px;
  }

  .button-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .copy-note {
    color: var(--muted);
    font-size: 0.9rem;
  }

  .confirm-box {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .response {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .response-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .status-ok {
    color: var(--ok);
  }

  .status-bad {
    color: var(--danger);
  }

  .sep {
    color: var(--muted);
    margin-inline: 2px;
  }

  .field-error-list {
    margin: 8px 0 0;
    padding-left: 20px;
  }
</style>
