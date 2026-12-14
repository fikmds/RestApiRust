<script lang="ts">
  import { onMount } from 'svelte';
  import {
    apiFetch,
    errorMessage,
    isSuccessStatus,
    NetworkError,
    parseJson,
  } from '../api';
  import { formatClock, formatDuration } from '../format';
  import type { Envelope, HealthData } from '../types';

  let {
    endpointCount,
    pluginCount,
    catalogState,
  }: {
    endpointCount: number | null;
    pluginCount: number | null;
    catalogState: 'loading' | 'ready' | 'error';
  } = $props();

  type HealthState =
    | { kind: 'loading' }
    | {
        kind: 'ok';
        status: string;
        version: string;
        latencyMs: number;
        checkedAt: Date;
      }
    | { kind: 'error'; message: string; checkedAt: Date };

  let health = $state<HealthState>({ kind: 'loading' });
  let checking = $state(false);

  async function check() {
    if (checking) return;
    checking = true;
    try {
      const response = await apiFetch('/api/health', { timeoutMs: 10_000 });
      const checkedAt = new Date();
      if (!isSuccessStatus(response.status)) {
        health = { kind: 'error', message: errorMessage(response), checkedAt };
        return;
      }
      const envelope = parseJson(response.bodyText) as Envelope<HealthData> | null;
      if (!envelope?.data?.status) {
        health = {
          kind: 'error',
          message: 'Respons /api/health tidak berbentuk envelope yang dikenal.',
          checkedAt,
        };
        return;
      }
      health = {
        kind: 'ok',
        status: envelope.data.status,
        version: envelope.data.version ?? '-',
        latencyMs: response.durationMs,
        checkedAt,
      };
    } catch (error) {
      health = {
        kind: 'error',
        message:
          error instanceof NetworkError
            ? error.message
            : 'Pemeriksaan kesehatan gagal.',
        checkedAt: new Date(),
      };
    } finally {
      checking = false;
    }
  }

  onMount(() => {
    void check();
  });
</script>

<section class="panel health" aria-label="Status API">
  <div class="health-main" aria-live="polite">
    {#if health.kind === 'loading'}
      <span class="dot dot-loading" aria-hidden="true"></span>
      <p><strong>Memeriksa API...</strong></p>
    {:else if health.kind === 'ok'}
      <span class="dot dot-ok" aria-hidden="true"></span>
      <p>
        <strong>API {health.status}</strong>
        <span class="sep" aria-hidden="true">·</span>
        versi {health.version}
        <span class="sep" aria-hidden="true">·</span>
        latensi {formatDuration(health.latencyMs)}
        <span class="sep" aria-hidden="true">·</span>
        dicek {formatClock(health.checkedAt)}
      </p>
    {:else}
      <span class="dot dot-error" aria-hidden="true"></span>
      <p>
        <strong>API tidak sehat.</strong>
        {health.message}
        <span class="sep" aria-hidden="true">·</span>
        dicek {formatClock(health.checkedAt)}
      </p>
    {/if}
  </div>

  <dl class="health-counts">
    <div>
      <dt>Endpoint</dt>
      <dd>
        {#if catalogState === 'ready' && endpointCount !== null}
          {endpointCount}
        {:else if catalogState === 'error'}
          gagal dimuat
        {:else}
          ...
        {/if}
      </dd>
    </div>
    <div>
      <dt>Plugin</dt>
      <dd>
        {#if catalogState === 'ready' && pluginCount !== null}
          {pluginCount}
        {:else if catalogState === 'error'}
          gagal dimuat
        {:else}
          ...
        {/if}
      </dd>
    </div>
  </dl>

  <button type="button" class="btn btn-small" onclick={check} disabled={checking}>
    {checking ? 'Mengecek...' : 'Cek lagi'}
  </button>
</section>

<style>
  .health {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 16px 24px;
    padding-block: 16px;
  }

  .health-main {
    display: flex;
    align-items: center;
    gap: 12px;
    flex: 1 1 280px;
    min-width: 0;
  }

  .dot {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    flex: none;
    background: var(--muted);
  }

  .dot-ok {
    background: var(--ok);
  }

  .dot-error {
    background: var(--danger);
  }

  .sep {
    color: var(--muted);
    margin-inline: 2px;
  }

  .health-counts {
    display: flex;
    gap: 24px;
    margin: 0;
  }

  .health-counts dt {
    color: var(--muted);
    font-size: 0.82rem;
  }

  .health-counts dd {
    margin: 0;
    font-size: 1.25rem;
    font-weight: 700;
    line-height: 1.2;
  }
</style>
