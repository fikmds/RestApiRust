<script lang="ts">
  import {
    apiFetch,
    errorMessage,
    fieldErrors,
    isSuccessStatus,
    NetworkError,
    parseJson,
    type ApiResponse,
  } from '../api';
  import { formatDuration, formatTimestamp } from '../format';
  import type { Envelope, Item, Pagination } from '../types';
  import MethodChip from './MethodChip.svelte';

  let { refreshSignal }: { refreshSignal: number } = $props();

  type LoadState = 'loading' | 'ready' | 'error';

  let items = $state<Item[]>([]);
  let pagination = $state<Pagination>({
    page: 1,
    per_page: 20,
    total: 0,
    total_pages: 0,
  });
  let loadState = $state<LoadState>('loading');
  let loadError = $state('');
  let statusMessage = $state('');

  let search = $state('');
  let sort = $state('id');
  let order = $state('asc');
  let perPage = $state(20);
  let tag = $state('');
  let hasDescription = $state('');
  let page = $state(1);

  let probe = $state<{
    method: string;
    item: Item;
    response: ApiResponse;
  } | null>(null);
  let probeError = $state('');
  let probing = $state('');

  let dialogEl = $state<HTMLDialogElement | null>(null);
  let deleteDialogEl = $state<HTMLDialogElement | null>(null);
  let nameInputEl = $state<HTMLInputElement | null>(null);
  let editing = $state<Item | null>(null);
  let deleting = $state<Item | null>(null);
  let formName = $state('');
  let formDescription = $state('');
  let formQuantity = $state('0');
  let formTags = $state('');
  let formErrors = $state<Record<string, string>>({});
  let formError = $state('');
  let saving = $state(false);
  let deletingBusy = $state(false);
  let lastTrigger: HTMLElement | null = null;

  let searchTimer: number | undefined;

  function buildListUrl(): string {
    const query = new URLSearchParams();
    query.set('page', String(page));
    query.set('per_page', String(perPage));
    query.set('sort', sort);
    query.set('order', order);
    if (search.trim()) query.set('search', search.trim());
    if (tag.trim()) query.set('tag', tag.trim());
    if (hasDescription) query.set('has_description', hasDescription);
    return `/api/items?${query.toString()}`;
  }

  async function load() {
    loadState = 'loading';
    loadError = '';
    try {
      const response = await apiFetch(buildListUrl());
      if (!isSuccessStatus(response.status)) {
        loadState = 'error';
        loadError = errorMessage(response);
        return;
      }
      const envelope = parseJson(response.bodyText) as Envelope<Item[]> | null;
      if (!envelope || !Array.isArray(envelope.data)) {
        loadState = 'error';
        loadError = 'Respons daftar item tidak berbentuk envelope yang dikenal.';
        return;
      }
      items = envelope.data;
      if (envelope.meta?.pagination) {
        pagination = envelope.meta.pagination;
      }
      loadState = 'ready';
    } catch (error) {
      loadState = 'error';
      loadError =
        error instanceof NetworkError
          ? error.message
          : 'Daftar item gagal dimuat.';
    }
  }

  // Muat awal, lalu muat ulang bila try-it mengubah data.
  let firstRun = true;
  $effect(() => {
    void refreshSignal;
    if (firstRun) {
      firstRun = false;
      void load();
      return;
    }
    void load();
  });

  function applyFilters() {
    page = 1;
    void load();
  }

  function onSearchInput() {
    window.clearTimeout(searchTimer);
    searchTimer = window.setTimeout(applyFilters, 400);
  }

  function resetFilters() {
    search = '';
    sort = 'id';
    order = 'asc';
    perPage = 20;
    tag = '';
    hasDescription = '';
    page = 1;
    void load();
  }

  function goToPage(next: number) {
    page = next;
    void load();
  }

  let hasActiveFilter = $derived(
    Boolean(search.trim() || tag.trim() || hasDescription),
  );

  async function probeItem(method: 'HEAD' | 'OPTIONS', item: Item) {
    probing = `${method}:${item.id}`;
    probeError = '';
    try {
      const response = await apiFetch(`/api/items/${item.id}`, { method });
      probe = { method, item, response };
    } catch (error) {
      probe = null;
      probeError =
        error instanceof NetworkError
          ? error.message
          : `Request ${method} gagal dikirim.`;
    } finally {
      probing = '';
    }
  }

  function openCreate(event: MouseEvent) {
    lastTrigger = event.currentTarget as HTMLElement;
    editing = null;
    formName = '';
    formDescription = '';
    formQuantity = '0';
    formTags = '';
    formErrors = {};
    formError = '';
    dialogEl?.showModal();
    nameInputEl?.focus();
  }

  function openEdit(item: Item, event: MouseEvent) {
    lastTrigger = event.currentTarget as HTMLElement;
    editing = item;
    formName = item.name;
    formDescription = item.description ?? '';
    formQuantity = String(item.quantity);
    formTags = item.tags.join(', ');
    formErrors = {};
    formError = '';
    dialogEl?.showModal();
    nameInputEl?.focus();
  }

  function closeDialog() {
    dialogEl?.close();
    lastTrigger?.focus();
  }

  function openDelete(item: Item, event: MouseEvent) {
    lastTrigger = event.currentTarget as HTMLElement;
    deleting = item;
    deleteDialogEl?.showModal();
  }

  function closeDelete() {
    deleteDialogEl?.close();
    lastTrigger?.focus();
  }

  function parseTags(): string[] {
    return formTags
      .split(',')
      .map((value) => value.trim())
      .filter(Boolean);
  }

  function validateForm(): boolean {
    const next: Record<string, string> = {};
    const name = formName.trim();
    if (!name) next.name = 'Nama wajib diisi.';
    else if (name.length > 100) next.name = 'Nama maks 100 karakter.';
    if (formDescription.length > 500) {
      next.description = 'Deskripsi maks 500 karakter.';
    }
    if (!/^\d+$/.test(formQuantity.trim())) {
      next.quantity = 'Jumlah harus bilangan bulat 0 atau lebih.';
    } else if (Number(formQuantity) > 1_000_000) {
      next.quantity = 'Jumlah maks 1000000.';
    }
    const tags = parseTags();
    if (tags.length > 10) next.tags = 'Tag maks 10.';
    else if (tags.some((value) => value.length > 50)) {
      next.tags = 'Tiap tag maks 50 karakter.';
    }
    formErrors = next;
    const first = Object.keys(next)[0];
    if (first) {
      const ids: Record<string, string> = {
        name: 'item-form-name',
        description: 'item-form-description',
        quantity: 'item-form-quantity',
        tags: 'item-form-tags',
      };
      if (ids[first]) document.getElementById(ids[first])?.focus();
      return false;
    }
    return true;
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!validateForm()) return;
    saving = true;
    formError = '';
    const description = formDescription.trim() ? formDescription : null;
    try {
      const response = editing
        ? await apiFetch(`/api/items/${editing.id}`, {
            method: 'PATCH',
            headers: { 'content-type': 'application/json' },
            // Deskripsi kosong dikirim sebagai null: menghapus deskripsi.
            body: JSON.stringify({
              name: formName.trim(),
              description,
              quantity: Number(formQuantity),
              tags: parseTags(),
            }),
          })
        : await apiFetch('/api/items', {
            method: 'POST',
            headers: { 'content-type': 'application/json' },
            body: JSON.stringify({
              name: formName.trim(),
              description,
              quantity: Number(formQuantity),
              tags: parseTags(),
            }),
          });
      if (!isSuccessStatus(response.status)) {
        // Rincian details.errors backend dipetakan ke field form
        // (tags[i] masuk ke field tags); sisanya tampil sebagai pesan umum.
        const serverErrors: Record<string, string> = {};
        for (const entry of fieldErrors(response)) {
          const field = entry.field.replace(/\[\d+\]$/, '');
          if (['name', 'description', 'quantity', 'tags'].includes(field)) {
            serverErrors[field] ??= entry.message;
          }
        }
        formErrors = serverErrors;
        formError =
          Object.keys(serverErrors).length > 0
            ? 'Server menolak isian ini. Periksa field yang ditandai di bawah.'
            : errorMessage(response);
        return;
      }
      statusMessage = editing
        ? `Item "${formName.trim()}" (id ${editing.id}) diperbarui.`
        : `Item "${formName.trim()}" ditambahkan.`;
      closeDialog();
      await load();
    } catch (error) {
      formError =
        error instanceof NetworkError
          ? error.message
          : 'Item gagal disimpan.';
    } finally {
      saving = false;
    }
  }

  async function confirmDelete() {
    if (!deleting) return;
    deletingBusy = true;
    try {
      const response = await apiFetch(`/api/items/${deleting.id}`, {
        method: 'DELETE',
      });
      if (!isSuccessStatus(response.status)) {
        statusMessage = `Gagal menghapus: ${errorMessage(response)}`;
        closeDelete();
        return;
      }
      statusMessage = `Item "${deleting.name}" (id ${deleting.id}) dihapus.`;
      closeDelete();
      if (items.length === 1 && page > 1) page -= 1;
      await load();
    } catch (error) {
      statusMessage =
        error instanceof NetworkError
          ? `Gagal menghapus: ${error.message}`
          : 'Gagal menghapus item.';
      closeDelete();
    } finally {
      deletingBusy = false;
    }
  }
</script>

<section
  class="panel"
  id="item"
  aria-labelledby="item-title"
  aria-busy={loadState === 'loading'}
>
  <div class="section-head">
    <div>
      <h2 id="item-title">Item</h2>
      <p>Kelola resource contoh <code>/api/items</code>.</p>
    </div>
    <button type="button" class="btn btn-primary" onclick={openCreate}>
      Tambah item
    </button>
  </div>

  <p class="notice notice-warn warning">
    Data item disimpan di memori server dan hilang saat server restart. API
    ini tanpa autentikasi: siapa pun yang bisa mengakses server bisa
    menambah, mengubah, dan menghapus item.
  </p>

  <form
    class="filters"
    onsubmit={(event) => {
      event.preventDefault();
      applyFilters();
    }}
    aria-label="Filter item"
  >
    <div class="field filter-search">
      <label for="item-search">Cari item</label>
      <input
        id="item-search"
        class="input"
        type="search"
        bind:value={search}
        oninput={onSearchInput}
        placeholder="Nama, deskripsi, atau tag"
        autocomplete="off"
      />
    </div>
    <div class="field">
      <label for="item-tag">Tag persis</label>
      <input
        id="item-tag"
        class="input"
        type="text"
        bind:value={tag}
        placeholder="Misalnya kopi"
        autocomplete="off"
      />
    </div>
    <div class="field">
      <label for="item-has-description">Deskripsi</label>
      <select
        id="item-has-description"
        class="input"
        bind:value={hasDescription}
        onchange={applyFilters}
      >
        <option value="">Semua</option>
        <option value="true">Punya deskripsi</option>
        <option value="false">Tanpa deskripsi</option>
      </select>
    </div>
    <div class="field">
      <label for="item-sort">Urutkan</label>
      <select
        id="item-sort"
        class="input"
        bind:value={sort}
        onchange={applyFilters}
      >
        <option value="id">Id</option>
        <option value="name">Nama</option>
        <option value="quantity">Jumlah</option>
        <option value="created_at">Tanggal dibuat</option>
      </select>
    </div>
    <div class="field">
      <label for="item-order">Arah</label>
      <select
        id="item-order"
        class="input"
        bind:value={order}
        onchange={applyFilters}
      >
        <option value="asc">Naik</option>
        <option value="desc">Turun</option>
      </select>
    </div>
    <div class="field">
      <label for="item-per-page">Per halaman</label>
      <select
        id="item-per-page"
        class="input"
        bind:value={perPage}
        onchange={applyFilters}
      >
        <option value={10}>10</option>
        <option value={20}>20</option>
        <option value={50}>50</option>
        <option value={100}>100</option>
      </select>
    </div>
    <div class="filter-actions">
      <button type="submit" class="btn">Terapkan</button>
      <button type="button" class="btn" onclick={resetFilters}>
        Reset filter
      </button>
    </div>
  </form>

  <p class="status-message" aria-live="polite">{statusMessage}</p>

  {#if loadState === 'loading'}
    <p class="notice" aria-live="polite">Memuat item...</p>
  {:else if loadState === 'error'}
    <div class="notice notice-error" role="alert">
      <p><strong>Daftar item gagal dimuat.</strong> {loadError}</p>
      <button type="button" class="btn btn-small retry" onclick={load}>
        Coba lagi
      </button>
    </div>
  {:else if items.length === 0}
    <div class="notice">
      {#if hasActiveFilter}
        <p>Tidak ada item yang cocok dengan filter ini.</p>
        <button type="button" class="btn btn-small retry" onclick={resetFilters}>
          Reset filter
        </button>
      {:else}
        <p>Belum ada item. Tambahkan item pertama dengan tombol Tambah item.</p>
      {/if}
    </div>
  {:else}
    <div class="table-wrap">
      <table class="data-table item-table">
        <thead>
          <tr>
            <th scope="col">Id</th>
            <th scope="col">Nama</th>
            <th scope="col">Jumlah</th>
            <th scope="col">Tag</th>
            <th scope="col">Dibuat</th>
            <th scope="col">Diubah</th>
            <th scope="col">Aksi</th>
          </tr>
        </thead>
        <tbody>
          {#each items as item (item.id)}
            <tr>
              <td data-label="Id"><span class="mono">{item.id}</span></td>
              <td data-label="Nama">
                <span class="item-name">{item.name}</span>
                {#if item.description}
                  <span class="item-description">{item.description}</span>
                {/if}
              </td>
              <td data-label="Jumlah">{item.quantity}</td>
              <td data-label="Tag">
                {#if item.tags.length > 0}
                  <span class="tag-list">
                    {#each item.tags as value (value)}
                      <span class="tag">{value}</span>
                    {/each}
                  </span>
                {:else}
                  -
                {/if}
              </td>
              <td data-label="Dibuat">{formatTimestamp(item.created_at)}</td>
              <td data-label="Diubah">{formatTimestamp(item.updated_at)}</td>
              <td data-label="Aksi">
                <span class="row-actions">
                  <button
                    type="button"
                    class="btn btn-small"
                    onclick={(event) => openEdit(item, event)}
                  >
                    Ubah
                  </button>
                  <button
                    type="button"
                    class="btn btn-small"
                    onclick={() => probeItem('HEAD', item)}
                    disabled={probing !== ''}
                  >
                    HEAD
                  </button>
                  <button
                    type="button"
                    class="btn btn-small"
                    onclick={() => probeItem('OPTIONS', item)}
                    disabled={probing !== ''}
                  >
                    OPTIONS
                  </button>
                  <button
                    type="button"
                    class="btn btn-small btn-danger"
                    onclick={(event) => openDelete(item, event)}
                  >
                    Hapus
                  </button>
                </span>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <nav class="pagination" aria-label="Halaman daftar item">
      <button
        type="button"
        class="btn btn-small"
        onclick={() => goToPage(page - 1)}
        disabled={page <= 1}
      >
        Sebelumnya
      </button>
      <p aria-live="polite">
        Halaman {pagination.page} dari {Math.max(pagination.total_pages, 1)}
        <span class="sep" aria-hidden="true">·</span>
        total {pagination.total} item
      </p>
      <button
        type="button"
        class="btn btn-small"
        onclick={() => goToPage(page + 1)}
        disabled={page >= pagination.total_pages}
      >
        Berikutnya
      </button>
    </nav>
  {/if}

  {#if probeError}
    <p class="notice notice-error probe-result" role="alert">{probeError}</p>
  {/if}

  {#if probe}
    <div class="probe-result" aria-live="polite">
      <div class="probe-head">
        <MethodChip method={probe.method} />
        <p>
          <span class="mono">/api/items/{probe.item.id}</span>
          ({probe.item.name})
          <span class="sep" aria-hidden="true">·</span>
          <strong
            class={isSuccessStatus(probe.response.status)
              ? 'status-ok'
              : 'status-bad'}
          >
            HTTP {probe.response.status}
            {probe.response.statusText}
          </strong>
          <span class="sep" aria-hidden="true">·</span>
          {formatDuration(probe.response.durationMs)}
        </p>
        <button
          type="button"
          class="btn btn-small"
          onclick={() => (probe = null)}
        >
          Tutup hasil
        </button>
      </div>
      <p class="hint">
        {#if probe.method === 'HEAD'}
          HEAD mengembalikan header saja tanpa body.
        {:else}
          OPTIONS mengembalikan header Allow berisi method yang didukung path
          ini.
        {/if}
      </p>
      <pre class="code-block">{probe.response.headers
          .map(([name, value]) => `${name}: ${value}`)
          .join('\n')}</pre>
    </div>
  {/if}
</section>

<dialog
  class="app-dialog"
  bind:this={dialogEl}
  aria-labelledby="item-dialog-title"
  onclose={() => lastTrigger?.focus()}
>
  <h2 id="item-dialog-title">
    {editing ? `Ubah item id ${editing.id}` : 'Tambah item'}
  </h2>
  <form class="dialog-form" onsubmit={save}>
    <div class="field">
      <label for="item-form-name">Nama (wajib)</label>
      <input
        id="item-form-name"
        class="input"
        type="text"
        bind:this={nameInputEl}
        bind:value={formName}
        maxlength="100"
        aria-invalid={formErrors.name ? 'true' : undefined}
        aria-describedby={formErrors.name ? 'item-form-name-error' : undefined}
        autocomplete="off"
      />
      {#if formErrors.name}
        <p class="error-text" id="item-form-name-error">{formErrors.name}</p>
      {/if}
    </div>
    <div class="field">
      <label for="item-form-description">Deskripsi</label>
      <textarea
        id="item-form-description"
        class="input"
        bind:value={formDescription}
        maxlength="500"
        rows="3"
        aria-invalid={formErrors.description ? 'true' : undefined}
        aria-describedby={formErrors.description
          ? 'item-form-description-error'
          : 'item-form-description-hint'}
      ></textarea>
      <p class="hint" id="item-form-description-hint">
        {editing
          ? 'Kosongkan untuk menghapus deskripsi yang ada.'
          : 'Opsional, maks 500 karakter.'}
      </p>
      {#if formErrors.description}
        <p class="error-text" id="item-form-description-error">
          {formErrors.description}
        </p>
      {/if}
    </div>
    <div class="field">
      <label for="item-form-quantity">Jumlah</label>
      <input
        id="item-form-quantity"
        class="input"
        type="text"
        inputmode="numeric"
        bind:value={formQuantity}
        aria-invalid={formErrors.quantity ? 'true' : undefined}
        aria-describedby={formErrors.quantity
          ? 'item-form-quantity-error'
          : undefined}
        autocomplete="off"
      />
      {#if formErrors.quantity}
        <p class="error-text" id="item-form-quantity-error">
          {formErrors.quantity}
        </p>
      {/if}
    </div>
    <div class="field">
      <label for="item-form-tags">Tag, pisahkan dengan koma</label>
      <input
        id="item-form-tags"
        class="input"
        type="text"
        bind:value={formTags}
        placeholder="Misalnya minuman, kopi"
        aria-invalid={formErrors.tags ? 'true' : undefined}
        aria-describedby={formErrors.tags ? 'item-form-tags-error' : undefined}
        autocomplete="off"
      />
      {#if formErrors.tags}
        <p class="error-text" id="item-form-tags-error">{formErrors.tags}</p>
      {/if}
    </div>
    {#if formError}
      <p class="notice notice-error" role="alert">{formError}</p>
    {/if}
    <div class="dialog-actions">
      <button type="submit" class="btn btn-primary" disabled={saving}>
        {saving ? 'Menyimpan...' : editing ? 'Simpan perubahan' : 'Tambah item'}
      </button>
      <button type="button" class="btn" onclick={closeDialog}>Batal</button>
    </div>
  </form>
</dialog>

<dialog
  class="app-dialog"
  bind:this={deleteDialogEl}
  aria-labelledby="delete-dialog-title"
  onclose={() => lastTrigger?.focus()}
>
  <h2 id="delete-dialog-title">Hapus item?</h2>
  {#if deleting}
    <p class="delete-text">
      Item <strong>"{deleting.name}"</strong> (id {deleting.id}) akan dihapus
      permanen dari memori server.
    </p>
  {/if}
  <div class="dialog-actions">
    <button
      type="button"
      class="btn btn-danger"
      onclick={confirmDelete}
      disabled={deletingBusy}
    >
      {deletingBusy ? 'Menghapus...' : 'Ya, hapus'}
    </button>
    <button type="button" class="btn" onclick={closeDelete}>Batal</button>
  </div>
</dialog>

<style>
  .section-head {
    display: flex;
    flex-wrap: wrap;
    align-items: start;
    justify-content: space-between;
    gap: 16px;
    margin-bottom: 16px;
  }

  .section-head p {
    color: var(--muted);
    margin-top: 4px;
  }

  .warning {
    margin-bottom: 16px;
  }

  .filters {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(160px, 100%), 1fr));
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

  .filter-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .status-message {
    min-height: 24px;
    margin-block: 12px;
    font-weight: 600;
  }

  .retry {
    margin-top: 12px;
  }

  .table-wrap {
    overflow-x: auto;
  }

  .item-name {
    display: block;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .item-description {
    display: block;
    color: var(--muted);
    font-size: 0.9rem;
  }

  .tag-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .row-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .pagination {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
    margin-top: 16px;
  }

  .sep {
    color: var(--muted);
    margin-inline: 2px;
  }

  .probe-result {
    margin-top: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .probe-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .probe-head p {
    flex: 1 1 240px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .status-ok {
    color: var(--ok);
  }

  .status-bad {
    color: var(--danger);
  }

  .hint {
    color: var(--muted);
    font-size: 0.88rem;
  }

  .dialog-form {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin-top: 16px;
  }

  .dialog-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 16px;
  }

  .delete-text {
    margin-top: 12px;
  }

  /* Tabel item menjadi blok berlabel di layar sempit. */
  @media (max-width: 720px) {
    .item-table thead {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip: rect(0 0 0 0);
    }

    .item-table,
    .item-table tbody,
    .item-table tr,
    .item-table td {
      display: block;
      width: 100%;
    }

    .item-table tr {
      border: 1px solid var(--border);
      border-radius: 6px;
      padding: 10px 12px;
      margin-bottom: 12px;
    }

    .item-table td {
      border-bottom: none;
      padding: 5px 0;
    }

    .item-table td::before {
      content: attr(data-label);
      display: block;
      color: var(--muted);
      font-size: 0.8rem;
      font-weight: 600;
    }
  }
</style>
