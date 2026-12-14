# Rust Axum REST API

REST API sederhana pakai **Rust + Axum**, arsitekturnya **plugin-based**: tiap
kelompok endpoint hidup sebagai plugin yang mendaftarkan route sekaligus
metadata-nya ke satu registry.

Data item disimpan **in-memory** saja (maksimal 10.000 item). Artinya data
hilang setiap server restart. Proyek ini **belum ada database, belum ada
auth, dan belum ada frontend** — fokusnya di fondasi API dan pola
plugin-nya dulu.

> ⚠️ **Belum ada auth.** Siapa pun yang bisa menjangkau server ini bisa
> membaca dan mengubah item lewat CRUD. Jangan ekspos ke publik untuk data
> beneran sebelum auth ditambahkan; untuk demo publik, anggap semua item
> bisa ditulis siapa saja yang tahu URL-nya.

## Struktur folder

```text
rust-axum-rest-api/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── RESEARCH.md          # catatan riset versi & keputusan framework
├── src/
│   ├── main.rs          # entry point (index) tipis
│   ├── lib.rs           # build_app(): perakitan aplikasi + daftar plugin
│   ├── modules/         # core bersama (bukan endpoint)
│   │   ├── config.rs    # HOST/PORT dari environment
│   │   ├── error.rs     # ApiError + error envelope
│   │   ├── response.rs  # success envelope + pagination
│   │   ├── state.rs     # AppState bersama
│   │   ├── registry.rs  # registry metadata + validasinya
│   │   ├── middleware.rs# x-request-id, timeout, security headers
│   │   └── extractors.rs# extractor JSON/query/path -> error envelope
│   └── plugins/
│       ├── mod.rs
│       ├── loader.rs    # loader plugin (route + metadata bersamaan)
│       ├── params.rs    # typed params: HttpMethod, ParamDef, EndpointMeta
│       ├── system.rs    # plugin sistem
│       └── items.rs     # plugin items (contoh resource)
└── tests/
    ├── api.rs           # integration test semua method + katalog
    └── registry.rs      # test kontrak registry/loader
```

Peran masing-masing:

| Bagian | Peran |
| --- | --- |
| `src/main.rs` | Entry point program. Membaca konfigurasi `HOST`/`PORT`, membangun aplikasi dari `lib.rs`, lalu menjalankan server. Logika bisnis tidak ditaruh di sini. |
| `src/lib.rs` | Merakit aplikasi: menyiapkan state bersama, memuat daftar plugin yang aktif, dan membangun router Axum dari registry. Menambah plugin baru didaftarkan di sini. |
| `src/modules/` | Modul pendukung yang dipakai bersama lintas plugin, misalnya format response, penanganan error, dan validasi. Bukan tempat endpoint. |
| `src/plugins/loader.rs` | Memuat plugin dan mendaftarkan route + metadata-nya ke registry. Di sinilah duplikat method + path ditolak. |
| `src/plugins/params.rs` | Definisi `ParamDef`, yaitu deskripsi parameter sebuah endpoint (nama, lokasi, wajib atau tidak, dan keterangan). Dipakai supaya metadata endpoint lengkap dan konsisten. |
| `src/plugins/system.rs` | Plugin sistem: halaman root, health check, daftar endpoint, dan TRACE. |
| `src/plugins/items.rs` | Plugin items: CRUD item yang disimpan in-memory. |

## Cara menjalankan

### 1. Install Rust

Kalau belum punya Rust, install lewat [rustup](https://rustup.rs):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Cek instalasinya:

```bash
rustc --version
cargo --version
```

### 2. Jalankan server

Dari folder proyek:

```bash
cargo run
```

Secara default server jalan di `127.0.0.1:3000`, jadi buka
<http://127.0.0.1:3000> atau panggil `http://127.0.0.1:3000/api/health`.

### 3. Ubah host dan port (opsional)

Host dan port diatur lewat environment variable `HOST` dan `PORT`:

```bash
HOST=0.0.0.0 PORT=8080 cargo run
```

| Variable | Default | Keterangan |
| --- | --- | --- |
| `HOST` | `127.0.0.1` | Alamat bind server: harus alamat IP atau `localhost` (hostname lain ditolak dan server gagal start). Pakai `0.0.0.0` kalau mau bisa diakses dari luar mesin ini — ingat, belum ada auth. |
| `PORT` | `3000` | Port server (0 = port bebas pilihan OS). |

## Daftar endpoint

Semua endpoint di bawah ini terdaftar di registry yang sama, jadi daftar
resminya juga bisa dilihat langsung dari server lewat `GET /api/endpoints`.

| Method | Path | Parameter | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/` | — | Info dasar API. |
| `GET` | `/api/health` | — | Health check, buat memastikan server hidup. |
| `GET` | `/api/endpoints` | Query opsional (string): `method`, `plugin`, `search` | Daftar semua endpoint + parameter + method dari registry. Filter digabung AND; `method` case-insensitive, nilai tak dikenal -> `400`; query tak dikenal -> `400`. |
| `TRACE` | `/api/system/trace` | — | Info trace request yang aman (tanpa echo header, lihat Keputusan desain). |
| `GET` | `/api/items` | Query opsional: `page` (integer, default 1), `per_page` (integer, default 20, 1..100), `search` (string, maks 100 char), `sort` (`id`\|`name`, default `id`), `order` (`asc`\|`desc`, default `asc`) | Daftar item dengan pagination, pencarian substring case-insensitive (name/description/tags), dan pengurutan. |
| `POST` | `/api/items` | Body JSON: `name` (string, **wajib**, maks 100 char), `description` (string/null, opsional, maks 500), `quantity` (integer, opsional, default 0, maks 1.000.000), `tags` (array string, opsional, default `[]`, maks 10 x 50 char) | Buat item baru -> `201` + header `Location: /api/items/{id}`. |
| `GET` | `/api/items/{id}` | Path: `id` (integer positif, wajib) | Ambil satu item; tidak ada -> `404`. |
| `PUT` | `/api/items/{id}` | Path: `id`; body sama seperti POST (`name` wajib, sisanya opsional) | Full replace: field opsional yang hilang jadi default/null. Id tidak ada -> `404` (PUT di sini tidak membuat resource baru). |
| `PATCH` | `/api/items/{id}` | Path: `id`; body JSON opsional semua: `name`, `description`, `quantity`, `tags` | Ubah sebagian field. Minimal satu field efektif; `description: null` menghapus deskripsi. Body kosong -> `422`. |
| `DELETE` | `/api/items/{id}` | Path: `id` | Hapus item -> `204 No Content` tanpa body. Tidak ada (termasuk DELETE kedua) -> `404`. |
| `HEAD` | `/api/items/{id}` | Path: `id` | Header saja (`content-type`, `content-length` sebesar body GET, `x-item-id`), tanpa body. Tidak ada -> `404` tanpa body. |
| `OPTIONS` | `/api/items` | — | `204` + header `Allow: GET, POST, OPTIONS`. |
| `OPTIONS` | `/api/items/{id}` | Path: `id` | `204` + header `Allow: GET, PUT, PATCH, DELETE, HEAD, OPTIONS` dan `Accept-Patch: application/json`. Tidak memeriksa keberadaan item. |

Contoh body untuk `POST`/`PUT` item:

```json
{
  "name": "Kopi arabika",
  "description": "Biji kopi sangrai medium",
  "quantity": 12,
  "tags": ["kopi", "minuman"]
}
```

Untuk `PATCH`, kirim field yang berubah saja, misalnya:

```json
{
  "quantity": 10
}
```

## Format response

Response JSON memakai **envelope** yang konsisten, biar client cukup
menangani satu bentuk saja.

### Sukses

```json
{
  "success": true,
  "data": {
    "id": 1,
    "name": "Kopi arabika",
    "description": "Biji kopi sangrai medium",
    "quantity": 12,
    "tags": ["kopi", "minuman"],
    "created_at": 1765684800,
    "updated_at": 1765684800
  }
}
```

`created_at`/`updated_at` adalah unix seconds. Semua response juga membawa
header `x-request-id`, `x-content-type-options: nosniff`, dan
`cache-control: no-store`.

Untuk response daftar (list), `data` berisi array dan ada `meta` untuk info
pagination:

```json
{
  "success": true,
  "data": [
    {
      "id": 1,
      "name": "Kopi arabika",
      "description": "Biji kopi sangrai medium",
      "quantity": 12,
      "tags": ["kopi", "minuman"],
      "created_at": 1765684800,
      "updated_at": 1765684800
    }
  ],
  "meta": {
    "pagination": {
      "page": 1,
      "per_page": 20,
      "total": 1,
      "total_pages": 1
    }
  }
}
```

Pengecualian: `DELETE` dan `OPTIONS` yang sukses membalas
`204 No Content` tanpa body, jadi tidak ada envelope. `HEAD` juga tanpa
body, sesuai aturan HTTP.

### Error

```json
{
  "success": false,
  "error": {
    "code": "NOT_FOUND",
    "message": "item 1 not found",
    "details": { "id": 1 }
  }
}
```

- `code`: kode error yang stabil dan bisa dicek program, jangan bergantung
  pada teks `message`.
- `message`: penjelasan singkat yang enak dibaca manusia.
- `details` (opsional) berisi konteks terstruktur: validasi semantik
  menyertakan `details.errors: [{field, message}]`, `405` menyertakan
  `details.allow`, error parsing menyertakan `details.reason`.
- Status yang dipakai: `400` JSON rusak/query/path tak terparse, `404`
  route/item tidak ada, `405` method salah (+ header `Allow`), `408`
  request timeout (10 detik), `413` body > 16 KiB, `415` content-type
  bukan JSON, `422` validasi, `500` internal (pesan generik), `507`
  store item penuh.

## Contoh curl

Contoh di bawah mengasumsikan server jalan di `127.0.0.1:3000`. Ganti `1`
dengan `id` item yang sebenarnya.

### GET

```bash
# Info API dan health check
curl http://127.0.0.1:3000/
curl http://127.0.0.1:3000/api/health

# Daftar endpoint, difilter
curl "http://127.0.0.1:3000/api/endpoints?method=GET&plugin=items&search=item"

# Daftar item dengan pagination, pencarian, dan pengurutan
curl "http://127.0.0.1:3000/api/items?page=1&per_page=20&search=kopi&sort=name&order=asc"

# Satu item
curl http://127.0.0.1:3000/api/items/1
```

### POST

```bash
curl -X POST http://127.0.0.1:3000/api/items \
  -H "Content-Type: application/json" \
  -d '{
    "name": "Kopi arabika",
    "description": "Biji kopi sangrai medium",
    "quantity": 12,
    "tags": ["kopi", "minuman"]
  }'
```

### PUT

Ganti item secara penuh. Hanya `name` yang wajib; field opsional yang
tidak dikirim menjadi default/null (bukan mempertahankan nilai lama):

```bash
curl -X PUT http://127.0.0.1:3000/api/items/1 \
  -H "Content-Type: application/json" \
  -d '{
    "name": "Kopi robusta",
    "description": "Biji kopi sangrai dark",
    "quantity": 8,
    "tags": ["kopi"]
  }'
```

### PATCH

Ubah sebagian field saja:

```bash
curl -X PATCH http://127.0.0.1:3000/api/items/1 \
  -H "Content-Type: application/json" \
  -d '{"quantity": 10}'
```

### DELETE

```bash
curl -X DELETE http://127.0.0.1:3000/api/items/1
```

Suksesnya `204 No Content` dan tidak ada body. Tambahkan `-i` kalau mau
melihat status dan header response-nya.

### HEAD

```bash
curl -I http://127.0.0.1:3000/api/items/1
```

`-I` membuat curl mengirim request `HEAD` dan hanya menampilkan header.

### OPTIONS

```bash
curl -i -X OPTIONS http://127.0.0.1:3000/api/items
curl -i -X OPTIONS http://127.0.0.1:3000/api/items/1
```

Lihat header `Allow` di response untuk daftar method yang didukung.

### TRACE

```bash
curl -X TRACE http://127.0.0.1:3000/api/system/trace
```

## Menambah plugin baru

Ikuti langkah ini supaya route dan metadata endpoint selalu sinkron:

1. **Buat file plugin baru**, misalnya `src/plugins/xxx.rs` (ganti `xxx`
   dengan nama plugin kamu).
2. **Deklarasikan modulnya** di `src/plugins/mod.rs`: tambah `pub mod xxx;`.
3. **Implementasikan trait `Plugin`** di file itu: `name()` mengembalikan
   nama plugin, `register()` mendaftarkan endpoint-endpointnya.
4. **Daftarkan handler + metadata + `ParamDef` bersamaan** per endpoint
   lewat satu panggilan `builder.route(meta, handler)`. Method dan path
   route diambil loader dari `meta` (loader yang membangun `MethodRouter`
   dari `meta.method`), jadi handler tidak bisa terlayani di method lain
   dari yang tertulis di katalog. Parameter lokasi `path` di metadata
   harus persis cocok dengan capture di path template, dan `meta.plugin`
   harus sama dengan `name()` plugin.
5. **Tambahkan plugin ke daftar di `src/lib.rs`**: import tipenya
   (`use plugins::{..., xxx::XxxPlugin};`) lalu masukkan ke `vec![...]`
   yang diberikan ke `load_plugins(...)` di dalam `build_app()`:

   ```rust
   let (router, registry) = load_plugins(vec![
       Box::new(SystemPlugin),
       Box::new(ItemsPlugin),
       Box::new(XxxPlugin), // plugin barumu
   ])
   ```
6. **Jalankan dan cek**: `cargo run`, lalu buka
   `GET /api/endpoints?plugin=xxx` untuk memastikan endpoint barumu muncul
   dengan metadata yang benar, dan coba panggil endpoint-nya langsung.

Catatan penting: registrasi yang konflik **ditolak dengan error saat
startup**, bukan panic dan bukan diam-diam tertimpa: duplikat method+path,
template ekuivalen (`/items/{id}` vs `/items/{name}`), path tidak valid,
parameter path yang tidak cocok dengan template, nama plugin duplikat, dan
`meta.plugin` yang beda dari nama plugin. Perbaiki salah satunya, misalnya
dengan mengganti path-nya.

Jangan taruh rahasia di `example`/`default` `ParamDef`: metadata itu
dipublikasikan apa adanya lewat `GET /api/endpoints`.

## Keputusan desain

- **Registry sebagai satu sumber kebenaran.** Handler, metadata, dan
  `ParamDef` didaftarkan bersamaan; loader membangun route dari
  `meta.method` + `meta.path` dan memvalidasi metadata (duplikat,
  template konflik, parameter path vs capture, nama plugin) sebelum
  router jadi. `GET /api/endpoints` membaca registry yang sama, dan
  header `Allow` OPTIONS/405 diturunkan darinya. `GET` tidak ikut
  melayani `HEAD` — HEAD hanya ada di path yang mendaftarkannya.
- **State masih terpusat (keputusan sadar).** `AppState` di core menyimpan
  registry + store plugin contoh `items`. Plugin route/metadata baru tidak
  perlu menyentuh core, tapi plugin yang butuh store sendiri saat ini
  menambah field di `AppState`; isolasi state per-plugin belum dibangun.
- **Batas pengaman bawaan.** Body request maks 16 KiB (`413`), timeout
  request 10 detik (`408`), store item maks 10.000 (`507`), panic handler
  dipetakan ke `500` envelope, dan semua response membawa
  `x-request-id` + header keamanan dasar. Ini pengaman demo, bukan
  pengganti auth/rate-limit untuk produksi.
- **TRACE yang aman, tanpa echo header.** `TRACE /api/system/trace` tidak
  memantulkan header request apa adanya, karena header bisa berisi data
  sensitif seperti cookie atau token otorisasi. Response-nya hanya berisi
  info trace yang aman ditampilkan.
- **`DELETE` membalas `204 No Content`.** Item sudah terhapus dan tidak ada
  data yang perlu dikembalikan, jadi body kosong memang yang paling jujur.
  Client cukup mengecek status code-nya.
- **Validasi `422` vs `400`.** `400 Bad Request` untuk request yang tidak
  bisa diparse: JSON rusak secara sintaks, query/path param tidak bisa
  diparsing (`page=abc`, `id=abc`, `id=0`). `422 Unprocessable Entity`
  untuk JSON yang sintaksnya benar tapi isinya ditolak: tipe field salah,
  field wajib hilang, field tak dikenal, `name` kosong, `quantity`
  negatif/di atas batas, `page=0`, body PATCH kosong. `415` bila
  content-type bukan JSON. Bedanya membantu client membedakan
  "request-ku rusak" dari "dataku ditolak".
- **Belum pakai OpenAPI/utoipa.** Metadata endpoint sudah lengkap di
  registry dan bisa dilihat lewat `GET /api/endpoints`, jadi untuk sekarang
  itu cukup. Menambah utoipa berarti dependensi dan anotasi tambahan di
  semua handler yang belum sebanding manfaatnya di tahap ini. Kalau nanti
  butuh dokumentasi OpenAPI beneran (misalnya buat generate client),
  registry yang ada adalah modal yang bagus untuk membangkitkannya.

## Cara test

Jalankan semua test dari folder proyek:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Test mencakup semua method di resource items, katalog `/api/endpoints`
(termasuk metadata parameter persis per endpoint dan filternya), penolakan
duplikat/template konflik di registry, bentuk error yang konsisten
(400/404/405/413/415/422), dan TRACE yang tidak meng-echo header.
