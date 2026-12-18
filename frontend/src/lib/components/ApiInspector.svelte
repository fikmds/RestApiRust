<script lang="ts">
  import type { ApiResponse } from '../api';
  import { isSuccessStatus, parseJson } from '../api';
  import { copyText, formatBytes, formatDuration } from '../format';
  import MethodChip from './MethodChip.svelte';

  let {
    method,
    url,
    requestBody = undefined,
    response,
  }: {
    method: string;
    url: string;
    requestBody?: string | undefined;
    response: ApiResponse;
  } = $props();

  let expanded = $state(false);
  let note = $state('');

  let prettyJson = $derived.by(() => {
    const parsed = parseJson(response.bodyText);
    return parsed === null
      ? response.bodyText
      : JSON.stringify(parsed, null, 2);
  });

  function buildCurl(): string {
    const fullUrl = `${window.location.origin}${url}`;
    const q = (s: string) => `'${s.replaceAll("'", "'\\''")}'`;
    const parts = [`curl -X ${method} ${q(fullUrl)}`];
    if (requestBody !== undefined) {
      parts.push(`-H 'content-type: application/json'`);
      parts.push(`-d ${q(requestBody)}`);
    }
    return parts.join(' \\\n  ');
  }

  async function copyUrl() {
    note = (await copyText(`${window.location.origin}${url}`))
      ? 'URL tersalin'
      : 'Gagal menyalin';
  }

  async function copyCurl() {
    note = (await copyText(buildCurl())) ? 'cURL tersalin' : 'Gagal menyalin';
  }

  async function copyJson() {
    note = (await copyText(prettyJson)) ? 'JSON tersalin' : 'Gagal menyalin';
  }
</script>

<div class="inspector">
  <div class="inspector-bar">
    <div class="inspector-meta">
      <MethodChip {method} />
      <code class="inspector-url">{url}</code>
      <span
        class="status-pill {isSuccessStatus(response.status) ? 'ok' : 'bad'}"
      >
        HTTP {response.status}
      </span>
      <span class="hint">{formatDuration(response.durationMs)}</span>
      <span class="hint">{formatBytes(response.bytesRead)}</span>
    </div>
    <div class="inspector-actions">
      <button type="button" class="btn btn-small" onclick={copyUrl}>
        Salin URL
      </button>
      <button type="button" class="btn btn-small" onclick={copyCurl}>
        Salin cURL
      </button>
      <button
        type="button"
        class="btn btn-small"
        aria-expanded={expanded}
        onclick={() => (expanded = !expanded)}
      >
        {expanded ? 'Tutup JSON' : 'Lihat JSON'}
      </button>
    </div>
  </div>
  {#if note}
    <p class="hint copy-feedback" aria-live="polite">{note}</p>
  {/if}
  {#if expanded}
    <div class="inspector-body">
      <div class="inspector-json-head">
        <span class="hint">Respons Envelope JSON</span>
        <button type="button" class="btn btn-small" onclick={copyJson}>
          Salin JSON
        </button>
      </div>
      <pre class="code-block">{prettyJson}</pre>
    </div>
  {/if}
</div>

<style>
  .inspector {
    margin-top: 16px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface-muted);
    padding: 10px 12px;
  }

  .inspector-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .inspector-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .inspector-url {
    font-size: 0.83rem;
    overflow-wrap: anywhere;
    color: var(--text);
  }

  .status-pill {
    font-size: 0.78rem;
    font-weight: 700;
    padding: 2px 8px;
    border-radius: 999px;
  }

  .status-pill.ok {
    background: var(--accent-soft);
    color: var(--ok);
  }

  .status-pill.bad {
    background: var(--danger-soft);
    color: var(--danger);
  }

  .inspector-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .copy-feedback {
    margin-top: 6px;
  }

  .inspector-body {
    margin-top: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .inspector-json-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
</style>
