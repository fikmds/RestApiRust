# Research — Versi & Routing (Rust + Axum REST API)

Researcher-1, per **2026-12-14**. Sumber primer diutamakan (docs.rs / crates.io /
GitHub upstream); bila halaman primer tidak terambil langsung oleh browsing,
ditandai jujur sebagai koroborasi sekunder. Semua URL di bawah disalin persis
dari hasil browsing, bukan dikarang.

## ⚠️ Koreksi mendesak untuk coder (dari Cargo.toml saat ini)

1. **`http-body-util = "0.2"` tidak akan resolve** — versi stabil terkini adalah
   **0.1.5** (2026-08-12). Pakai `"0.1"`.
2. **`tower-http = "0.6"` bukan yang terkini** — stabil terkini **0.7.1**, dan
   itulah pasangan axum 0.8.9. Naikkan ke `"0.7"`.
3. Sisanya (`axum "0.8"`, `tokio "1"`, `tower "0.5"`, `serde "1"`,
   `serde_json "1"`, `thiserror "2"`, `tracing "0.1"`,
   `tracing-subscriber "0.3"`) sudah mengarah ke garis yang benar; Cargo akan
   mengambil patch terkini di bawah ini. Pastikan `Cargo.lock` benar-benar
   mengunci `serde_json >= 1.0.157` dan `serde >= 1.0.230` (lihat catatan
   keamanan/yank di tabel).

## Tabel versi stabil terkini (2026-12-14)

| Crate | Versi terpilih | Tanggal rilis | Requirement Cargo | Sumber (persis dari browsing) |
|---|---|---|---|---|
| axum | **0.8.9** | 2026-04-14 | `axum = "0.8"` | https://docs.rs/crate/axum/latest/source/src/lib.rs (judul halaman "axum 0.8.9", crawl 2026-12-14); https://lib.rs/crates/axum (0.8.9, Apr 14, 2026; MSRV 1.80) |
| tokio | **1.54.2** | 2026-12-11 | `tokio = "1"` | https://raw.githubusercontent.com/tokio-rs/tokio/master/tokio/CHANGELOG.md ("1.54.2 (December 11th, 2026)"); https://github.com/tokio-rs/tokio (README `version = "1.54.2"`, MSRV 1.85); https://crates.io/crates/tokio |
| tower | **0.5.3** | 2026-01-12 | `tower = "0.5"` | https://docs.rs/crate/tower/latest/source/Cargo.toml (judul "tower 0.5.3"); tanggal dikoroborasi https://hysenlabs.com/projects/tower-rs-tower |
| tower-http | **0.7.1** | (0.7.0: 2026-06-15) | `tower-http = "0.7"` | https://docs.rs/crate/tower-http/latest (judul "tower-http 0.7.1", MSRV 1.65); https://docs.rs/crate/tower-http/latest/source/Cargo.toml (`version = "0.7.1"`); https://lib.rs/crates/tower-http |
| serde | **1.0.230** | 2026-12-08 | `serde = "1"` | Koroborasi (halaman crates.io langsung tidak terambil): https://vigia.coredls.cloud/crates/serde ("latest stable 1.0.230, published 2026-12-08, verified 2026-12-13", sumber crates.io); https://github.com/Pixel-CLI/pixel/pull/1567 (serde 1.0.229 **yanked**, naik ke 1.0.230) |
| serde_json | **1.0.157** | 2026-12-07 | `serde_json = "1"` | Koroborasi: https://github.com/velopack/velopack/issues/1215 (1.0.157 terbit 2026-12-07, memperbaiki RUSTSEC-2026-0649 & RUSTSEC-2026-0650); https://github.com/Jybbs/prose/issues/897. Indeks docs.rs masih menampilkan 1.0.154 — jangan jadikan patokan. |
| thiserror | **2.0.21** | 2026-09-23 | `thiserror = "2"` | Koroborasi: https://www.packagetrack.dev/cargo/thiserror ("2.0.21 23 Sep 2026", latest stable); https://sharpskill.dev/en/blog/rust/rust-error-handling-result-option-thiserror-anyhow (versi Desember 2026: 2.0.21) |
| tracing | **0.1.44** | 2025-12-18 | `tracing = "0.1"` | https://docs.rs/crate/tracing/latest/source/CHANGELOG.md ("0.1.44 (December 18, 2025)"; 0.1.42 yanked); https://crates.io/crates/tracing |
| tracing-subscriber | **0.3.23** | 2026-03-13 | `tracing-subscriber = "0.3"` | https://docs.rs/crate/tracing-subscriber/0.3.23/source/Cargo.toml (`version = "0.3.23"`); https://vigia.coredls.cloud/crates/tracing-subscriber (latest stable 0.3.23, verified 2026-12-09) |
| http-body-util | **0.1.5** | 2026-08-12 | `http-body-util = "0.1"` | Koroborasi: https://crestoftech.com/packages/crates/http-body-util ("Latest version v0.1.5, Last release AUG 12, 2026", data registry crates.io); https://vulertsecurity.com/vuln-db/crates-io/http-body-util (daftar versi s.d. 0.1.5) |

Catatan MSRV gabungan: yang paling tinggi adalah **tokio 1.54.x → Rust 1.85**
(axum 0.8.9 sendiri 1.80). Toolchain di bawah 1.85 akan gagal build dengan
tokio terkini; alternatifnya pin tokio ke garis LTS 1.53.x (MSRV 1.71) —
tapi untuk proyek baru, pakai toolchain ≥ 1.85 saja.

Catatan keamanan: `serde_json < 1.0.157` kena RUSTSEC-2026-0649/0650 (dan
-0659 menurut salah satu sumber) — requirement `"1"` aman selama lockfile
fresh. `serde 1.0.229` yanked; `"1"` akan mengambil 1.0.230.

## API axum 0.8.9 — yang terverifikasi

Sumber utama: https://docs.rs/crate/axum/latest/source/src/lib.rs (source
0.8.9, dibaca langsung), ditambah ringkasan perilaku yang konsisten dari
https://skillmd.com/skills/dgesteves/axum-0-8 dan
https://www.irurueta.com/backend/axum/routing.html (keduanya menyatakan
dicek terhadap axum 0.8.9) serta
https://skillmd.com/skills/impertio-studio/axum-core-router. Klaim perilaku
runtime tetap harus dibuktikan test coder, bukan dipercaya dari ringkasan.

### Path syntax: `{id}`, bukan `:id`

- axum 0.8 memakai `/users/{id}` dan wildcard `/files/{*path}`.
  Sintaks 0.7 (`:id`, `*rest`) **panic saat router dibangun** (startup),
  bukan diam-diam jadi literal — bagus, kesalahan ketahuan cepat.
  Contoh resmi di source 0.8.9: `.route("/users/{id}", get(...))`.
- Capture bisa di tengah segmen (`/books/isbn-{id}`); literal `{`/`}` ditulis
  dobel (`/{{literal}}`).
- `Path<T>`: satu capture → `Path<u64>`; banyak → tuple `Path<(String, u64)>`
  atau struct `Deserialize` yang nama field-nya cocok. Jumlah capture tidak
  cocok dengan tipe = **500 saat runtime**, jadi samakan persis.

### Method routing

- Fungsi bebas di `axum::routing`: `get`, `post`, `put`, `patch`, `delete`,
  `head`, `options`, `trace`, `connect`, `any`, `on(MethodFilter, handler)`,
  masing-masing punya saudara `*_service`. Semuanya mengembalikan
  `MethodRouter`; nama yang sama bisa di-chain:
  `get(list).post(create)`, `get(show).put(update).delete(remove)`.
- Satu `route(path, method_router)` = satu path + semua method-nya.
  Memanggil `route` dua kali untuk path sama **menggabungkan** method router;
  mendaftarkan method yang sama dua kali untuk path sama → panic
  "Overlapping method route".
- Path cocok tapi method tidak terdaftar → otomatis **405** + header `Allow`
  (body kosong secara default). Path tidak cocok sama sekali → fallback
  (default **404**, body kosong). Request method-salah pada path valid
  **tidak pernah** sampai ke `Router::fallback`.

### Merge & fallback (tiga hal berbeda, jangan tertukar)

- `Router::merge(other)` — meratakan route router lain di level yang sama
  (tanpa prefix; beda dengan `nest(prefix, ...)`).
- `MethodRouter::merge(other)` — menggabungkan dua method-router untuk satu
  path. Dua method-router yang **keduanya punya fallback** tidak bisa
  di-merge → panic.
- `Router::fallback(handler)` — untuk path tak dikenal (404).
- `MethodRouter::fallback(handler)` — untuk method tak dikenal pada path itu
  (405 kustom per-path). Axum tetap mengisi header `Allow` kecuali response
  fallback sudah mengisinya sendiri.
- `Router::method_not_allowed_fallback(handler)` — 405 kustom router-wide.
  **Urutan penting:** ia memasang fallback ke `MethodRouter` yang *sudah
  terdaftar sebelumnya*, jadi panggil **setelah** semua `route(...)`, sebelum
  `with_state`/layer akhir. Route yang ditambah sesudahnya tidak ikut.
- Dua `Router` yang keduanya punya `fallback` tidak bisa di-`merge`
  (panic); solusinya `reset_fallback()` pada salah satu, atau pasang
  fallback sekali saja di router terluar. Untuk REST API JSON: pasang
  `fallback` (404 JSON) + `method_not_allowed_fallback` (405 JSON) sekali di
  router utama, setelah semua route terdaftar.

### State

- Pola resmi 0.8.9: `Router::new().route("/", get(handler)).with_state(shared)`
  dengan handler `async fn handler(State(state): State<Arc<AppState>>)`.
- `Router<S>` dengan `S != ()` artinya router *kekurangan* state `S`; hanya
  `Router<()>` yang bisa diberikan ke `axum::serve`. Jadi `with_state`
  wajib dipanggil sebelum serve (compiler yang menegakkan).
- State di-clone per request → bungkus `Arc<AppState>`, atau derive `Clone`
  bila semua field murah di-clone. Substate via `FromRef` (derive butuh
  feature `macros`).
- Semua sub-router yang di-merge/nest harus punya tipe state yang sama;
  samakan dengan `with_state` di masing-masing bila perlu.

### Extractor rejection (status default, body text/plain)

Rejection tidak masuk ke error type handler kecuali ditangani eksplisit —
untuk API JSON yang konsisten, ambil `Result<Json<T>, JsonRejection>` (dan
saudaranya) lalu petakan dengan `rejection.status()` + `rejection.body_text()`
supaya status axum dipertahankan tapi body jadi JSON kita.

| Extractor | Kondisi | Status |
|---|---|---|
| `Json<T>` | Content-Type bukan `application/json` | **415** |
| `Json<T>` | JSON syntax error / body kosong / trailing chars | **400** |
| `Json<T>` | JSON valid tapi shape/tipe field salah, field hilang | **422** |
| `Json<T>` | Body melebihi limit (default 2 MB) | **413** |
| `Query<T>` | Query string gagal deserialize (field hilang/tipe salah) | **400** |
| `Path<T>` | Capture gagal parse ke tipe target (mis. `abc` → `u64`) | **400** |

Risiko terkait:

- `Json<T>` adalah extractor body → harus jadi parameter **terakhir** handler.
- `Query<T>` dengan field `Vec<String>` untuk `?tags=a&tags=b` gagal 400
  (keterbatasan serde_urlencoded); pakai `Query<Vec<(String, String)>>` atau
  axum-extra bila perlu multi-value. Field opsional → `Option<T>` /
  `#[serde(default)]`. `Option<Query<T>>` tidak compile di 0.8.
- Enum rejection `#[non_exhaustive]` → selalu sediakan arm `_` saat match.
- Naikkan limit body hanya lewat `DefaultBodyLimit`/`RequestBodyLimitLayer`
  secara sadar; default 2 MB menghasilkan 413 di atas.

### Graceful shutdown

API terkini (sejak 0.7, tetap di 0.8; `axum::Server::bind` lama sudah tidak
ada):

```rust
let listener = tokio::net::TcpListener::bind(addr).await?;
axum::serve(listener, app)
    .with_graceful_shutdown(shutdown_signal())
    .await?;
```

`shutdown_signal()` = future yang resolve saat Ctrl+C (`tokio::signal::ctrl_c()`)
atau SIGTERM di Unix (`tokio::signal::unix::signal(SignalKind::terminate())`,
di-`#[cfg(unix)]`, cabang non-unix `std::future::pending()`), digabung
`tokio::select!`. Saat future resolve: server berhenti menerima koneksi baru,
menunggu request in-flight selesai, baru `serve(...).await` return — cleanup
(pool, dsb.) ditaruh setelahnya. Butuh feature tokio `signal` (sudah ada di
Cargo.toml coder) + `macros`, `rt-multi-thread` untuk `#[tokio::main]`.
Sumber pola: https://rs4ts.dev/28-production/02-graceful-shutdown/ dan
https://bytelearn.dev/rust-web-services/graceful-shutdown (keduanya axum 0.8).

### Keputusan TRACE (dan CONNECT/HEAD/OPTIONS)

- `routing::trace` **ada** di axum 0.8 (begitu juga `connect`), tapi
  **keputusan: jangan daftarkan handler TRACE** untuk resource REST mana pun.
  TRACE tidak punya kegunaan REST, berisiko echo header (XST) dan sering
  diblokir proxy; perilaku yang benar untuk klien adalah **405 + Allow**
  dari method-router, dan itu yang terjadi otomatis bila tidak didaftarkan.
  Test harus menegaskan `TRACE /items` → 405, bukan 200. Hal yang sama untuk
  CONNECT (bukan untuk REST origin server).
- `options`: jangan buat handler manual bila nanti pakai CORS — biarkan
  `tower_http::cors::CorsLayer` (feature `cors` di tower-http 0.7) yang
  menjawab preflight; handler OPTIONS manual bisa bentrok dengannya.
- `head`: daftarkan eksplisit hanya bila memang dibutuhkan, dan buktikan
  perilakunya dengan test (jangan berasumsi GET otomatis melayani HEAD
  beserta header-nya) sebelum mengandalkannya di kontrak API.

## Ringkasan risiko untuk coder

1. `http-body-util "0.2"` → ganti `"0.1"` (0.1.5); `tower-http "0.6"` → `"0.7"` (0.7.1).
2. Toolchain ≥ Rust 1.85 untuk tokio 1.54.2 (MSRV gabungan tertinggi).
3. Path selalu `{id}`/`{*rest}`; `:id` panic saat startup.
4. `method_not_allowed_fallback` dipanggil setelah semua route; fallback
   hanya sekali di router terluar (merge dua fallback = panic).
5. Rejection extractor default-nya text/plain (400/413/415/422) — petakan
   eksplisit ke JSON error kita, pertahankan `rejection.status()`.
6. `Json` extractor terakhir; `Query` tidak mendukung `Vec` multi-value.
7. TRACE/CONNECT tidak didaftarkan → 405 + Allow (uji di test).
8. Lockfile harus memuat serde_json ≥ 1.0.157 & serde ≥ 1.0.230.

## Keputusan final yang diterapkan (integrasi, 2026-12-14)

- Versi terpilih di `Cargo.toml`: axum `0.8`, tokio `1` (features
  `macros, net, rt-multi-thread, signal, sync, time`), tower-http `0.7`
  (features `catch-panic, trace`), serde `1` derive, serde_json `1`,
  thiserror `2`, tracing `0.1`, tracing-subscriber `0.3`; dev: tower
  `0.5` util, http-body-util `0.1`. `Cargo.lock` mengunci versi persisnya.
- Registry manual dipilih, bukan utoipa/OpenAPI: format katalog yang
  diminta (`GET /api/endpoints`: endpoint + parameter path/query/header/
  body + method) adalah format custom datar; OpenAPI tidak punya lokasi
  parameter `body` (requestBody terpisah), jadi utoipa tetap butuh lapisan
  transformasi. Loader membangun route dari `meta.method` + `meta.path`
  dan memvalidasi metadata, sehingga katalog tidak drift dari route.
  Kalau nanti butuh OpenAPI beneran, jalur yang disarankan riset adalah
  utoipa-axum `OpenApiRouter` + `routes!`, dengan `/api/endpoints`
  diturunkan dari spec itu.
- TRACE: menyimpang dari rekomendasi awal riset ("jangan daftarkan")
  karena kebutuhan method lengkap. Komprominya: satu endpoint diagnostik
  `TRACE /api/system/trace` yang handler-nya tidak mengambil extractor
  request/header/body sama sekali dan hanya mengembalikan
  `{method, path}` — tidak ada echo yang bisa membocorkan cookie/token
  (mitigasi XST), plus `cache-control: no-store`. TRACE di path lain
  tetap `405 + Allow` tanpa TRACE (diuji). Untuk produksi beneran,
  pertimbangkan mematikan endpoint ini; scanner keamanan tetap akan
  menandai TRACE 200 sebagai temuan.
- HEAD didaftarkan eksplisit hanya di `HEAD /api/items/{id}`; loader
  memakai `MethodFilter::GET` sehingga GET tidak ikut melayani HEAD di
  path mana pun (diuji: `HEAD /api/health` -> 405, Allow persis `GET`).
- OPTIONS dijawab handler eksplisit per path dengan `Allow` yang
  diturunkan dari registry. Belum ada CORS; bila nanti ditambah
  `CorsLayer`, bedakan preflight dari OPTIONS biasa.

## Addendum 2026-12-14: pilihan frontend dashboard

Snapshot di atas tidak ditulis ulang; addendum ini menambah keputusan
frontend dan menandai status koreksi lama.

### Status koreksi lama: sudah diterapkan

Dua koreksi mendesak di awal dokumen ini sudah diterapkan di `Cargo.toml`
yang sekarang: `http-body-util = "0.1"` (bukan `"0.2"`) dan
`tower-http = "0.7"` dengan features `catch-panic, trace` (bukan `"0.6"`).
Sisanya sesuai tabel versi: axum `0.8`, tokio `1`, tower `0.5` (dev),
serde `1`, serde_json `1`, thiserror `2`, tracing `0.1`,
tracing-subscriber `0.3`. Jadi bagian "Koreksi mendesak untuk coder" di
atas statusnya selesai, tinggal jadi catatan sejarah.

### Kebutuhan frontend

Dashboard kecil di root `/`: daftar item + CRUD, katalog endpoint dari
`GET /api/endpoints`, status health. Disajikan sebagai file statis oleh
backend yang sama (`STATIC_DIR`, atau pencarian otomatis `frontend/dist`), jadi tidak ada
server frontend terpisah di produksi. Konsekuensi kontrak: info API JSON
pindah dari `GET /` ke `GET /api` (breaking change), dan root frontend
berada di luar katalog registry. Implementasi akhirnya
(`src/modules/frontend.rs`): `STATIC_DIR` tidak diset = cari otomatis
`frontend/dist` relatif CWD lalu ancestor executable (hanya diterima bila
ada `index.html`); direktori statis hilang/tanpa `index.html` membuat
path frontend membalas 404 error envelope sementara API tetap jalan,
path SPA tanpa ekstensi jatuh ke `index.html`, dan aset berekstensi yang
hilang 404 envelope. Versi terpasang di `frontend/package.json`: svelte
`^5.61.0`, vite `^8.4.2`, `@sveltejs/vite-plugin-svelte` `^7.3.3`,
node `>=20.19.0`.

### Perbandingan bukti

| Pilihan | Ukuran bundle | Toolchain di dekstop | Catatan |
|---|---|---|---|
| **Svelte 5.61 + Vite 8.4.2 (dipilih)** | build lokal nyata **36,2 kB gzip** total (JS 32,13 + CSS 3,72 + index 0,46 kB gzip, theme-init 416 B); estimasi awal 16-30 kB | Node >= 20.19 (`engines` package.json), dekstop Node 22 | Compiler Svelte membuang runtime besar; output HTML/CSS/JS statis biasa, disajikan Axum apa adanya. Dev server Vite menyediakan proxy `/api` ke backend. |
| React + Vite | **69,5 kB gzip** whole page | Node 22 siap | Pengukuran 6 Des 2026. Runtime React + ReactDOM ikut terkirim; untuk dashboard sekecil ini selisihnya terasa, walau ekosistemnya paling besar. |
| Leptos CSR (WASM) | realistis **180-260 kB brotli** | trunk + target wasm **belum ada** di dekstop | Satu bahasa Rust memang menggoda, tapi perlu install trunk, target `wasm32-unknown-unknown`, dan build lebih lambat; bundle WASM jauh lebih besar dari JS hasil Svelte untuk UI sekecil ini. |
| Dioxus web (WASM) | **220-320 kB brotli** | toolchain wasm belum ada | Sama seperti Leptos, plus ekosistem web-nya lebih muda. |
| Yew (WASM) | **260-400 kB brotli** | toolchain wasm belum ada | Paling berat di antara kandidat untuk dashboard ini. |

Catatan kejujuran angka: angka React adalah pengukuran whole page
6 Des 2026; angka Svelte sekarang sudah pengukuran build lokal proyek
ini (svelte 5.61, vite 8.4.2): JS 32,13 kB gzip, CSS 3,72 kB gzip,
`index.html` 0,46 kB gzip, `theme-init.js` 416 B, total 36,2 kB gzip —
sedikit di atas estimasi awal 16-30 kB, kesimpulan perbandingannya tidak
berubah. Angka WASM adalah kisaran realistis brotli untuk aplikasi CSR
sekelas dashboard, bukan pengukuran proyek ini. Perbandingan gzip vs brotli juga tidak
persis setara; brotli biasanya lebih kecil dari gzip untuk konten sama,
jadi keunggulan Svelte di tabel ini tidak dibesar-besarkan oleh satuan.

### Keputusan

**Svelte 5 + Vite.** Alasannya, urut dari yang paling menentukan:

1. Bundle terkecil untuk kebutuhan ini (terukur 36,2 kB gzip total,
   lawan 69,5 kB React dan 180 kB+ brotli untuk semua kandidat WASM).
2. Toolchain sudah siap: Node 22 ada di dekstop, `npm ci && npm run build`
   langsung jalan. Kandidat WASM butuh trunk/target wasm yang belum
   terpasang, jadi deploy ikut tertahan urusan toolchain.
3. Output statis sederhana cocok dengan model penyajian backend
   (`STATIC_DIR`); dev proxy Vite menutup kebutuhan development tanpa CORS.
4. Dashboard ini tidak butuh berbagi tipe/logika Rust dengan backend
   sampai sepadan dengan biaya WASM; kontrak JSON + katalog
   `/api/endpoints` sudah jadi sumber kebenaran bersama.

Yang dikorbankan: tidak satu bahasa dengan backend, dan perlu Node saat
build (tidak saat runtime; runtime tetap binary Rust + file statis).

### Sumber

- Svelte: https://svelte.dev/docs
- Vite: https://vite.dev
- Leptos: https://book.leptos.dev
- Dioxus: https://dioxuslabs.com
- Yew: https://yew.rs

URL di atas adalah pintu masuk dokumentasi resmi masing-masing proyek,
sesuai catatan research frontend; angka bundle di tabel adalah hasil
pengukuran/estimasi yang diringkas di addendum ini, bukan klaim dari
halaman-halaman tersebut.
