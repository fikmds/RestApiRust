//! Logika + store plugin `items`, tanpa urusan HTTP: tidak ada `Json`,
//! `IntoResponse`, status code, maupun header di file ini. Handler
//! ([`super::handlers`]) memetakan [`ServiceError`] ke envelope/status.
//!
//! Store adalah `AppState.items` (`tokio::sync::RwLock<BTreeMap>`):
//! RwLock tokio tidak punya poisoning, jadi tidak ada jalur lock-poison
//! yang perlu dipetakan ke error internal, dan tidak ada `unwrap()` atas
//! hasil lock. Kegagalan internal (jam sistem sebelum epoch, id bentrok)
//! menjadi [`ServiceError::Internal`].
//!
//! Keputusan yang disengaja:
//! - List menyaring + mengurutkan referensi item di bawah read lock dan
//!   hanya meng-clone halaman terpilih, bukan seluruh hasil filter.
//! - Tie-breaker urutan selain `id` selalu `id` menaik, termasuk saat
//!   `order=desc` (yang dibalik hanya kunci urutan utamanya).
//! - Create memeriksa kapasitas (`state.limits.max_items`) di bawah
//!   write lock SEBELUM mengalokasikan id, jadi store penuh tidak
//!   membakar id dan tidak ada celah race antar-create bersamaan.
//! - Replace/patch atomik di bawah satu write lock; `updated_at` selalu
//!   berubah (minimal `updated_at` lama + 1 detik) walau update terjadi
//!   dalam detik yang sama dengan pembuatan/update sebelumnya, dan tidak
//!   pernah mundur. Konsekuensinya update sangat rapat bisa membuat
//!   `updated_at` mendahului jam dinding beberapa detik.
//! - Timestamp unix seconds (u64), sama seperti sebelumnya.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::modules::state::AppState;

use super::types::{
    CreateItem, Item, ListItemsQuery, PatchItem, ReplaceItem, SortField, SortOrder,
};

/// Kegagalan service; handler yang menentukan status + envelope-nya.
#[derive(Debug)]
pub(crate) enum ServiceError {
    /// Item dengan id ini tidak ada.
    NotFound(u64),
    /// Store sudah mencapai `max` item; create ditolak sebelum
    /// mengalokasikan id.
    StoreFull { max: usize },
    /// Satu field query tidak valid terhadap konfigurasi server
    /// (mis. `per_page` melebihi `limits.max_per_page`).
    InvalidQueryField {
        field: &'static str,
        code: &'static str,
        message: String,
    },
    /// Patch tanpa field apa pun (pertahanan lapis kedua; parsing body
    /// normalnya sudah menolak ini sebagai `NO_FIELDS`).
    NoFields,
    /// Kesalahan internal; pesan hanya untuk log server.
    Internal(String),
}

pub(crate) type ServiceResult<T> = Result<T, ServiceError>;

/// Satu halaman hasil list beserta total sebelum paginasi.
#[derive(Debug)]
pub(crate) struct ListPage {
    pub items: Vec<Item>,
    pub page: u64,
    pub per_page: u64,
    pub total: u64,
}

fn now_unix_secs() -> ServiceResult<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| ServiceError::Internal("system clock is before the unix epoch".to_string()))
}

/// `updated_at` berikutnya: selalu lebih besar dari yang lama dan tidak
/// pernah di belakang jam dinding.
fn next_updated_at(previous: u64, now: u64) -> u64 {
    now.max(previous.saturating_add(1))
}

// ---------------------------------------------------------------------------
// List: filter + sort + paginate atas referensi
// ---------------------------------------------------------------------------

fn matches_filters(
    item: &Item,
    query: &ListItemsQuery,
    needle: Option<&str>,
    tag: Option<&str>,
) -> bool {
    if let Some(needle) = needle {
        let hit = item.name.to_lowercase().contains(needle)
            || item
                .description
                .as_deref()
                .is_some_and(|text| text.to_lowercase().contains(needle))
            || item
                .tags
                .iter()
                .any(|tag| tag.to_lowercase().contains(needle));
        if !hit {
            return false;
        }
    }
    if let Some(tag) = tag {
        // Filter tag eksak (bukan substring), case-insensitive.
        if !item.tags.iter().any(|entry| entry.to_lowercase() == tag) {
            return false;
        }
    }
    if let Some(has_description) = query.has_description {
        if item.description.is_some() != has_description {
            return false;
        }
    }
    true
}

/// Saring, urutkan, dan paginasi referensi item; hanya item pada
/// halaman terpilih yang di-clone keluar.
fn select_page(items: Vec<&Item>, query: &ListItemsQuery) -> (Vec<Item>, u64) {
    let needle = query.search.as_deref().map(str::to_lowercase);
    let tag = query.tag.as_deref().map(str::to_lowercase);

    // Decorate-sort-undecorate: kunci lowercase nama dihitung sekali per
    // item yang lolos filter, bukan dua alokasi per perbandingan.
    let mut decorated: Vec<(String, &Item)> = items
        .into_iter()
        .filter(|item| matches_filters(item, query, needle.as_deref(), tag.as_deref()))
        .map(|item| {
            let key = match query.sort {
                SortField::Name => item.name.to_lowercase(),
                _ => String::new(),
            };
            (key, item)
        })
        .collect();

    decorated.sort_by(|(key_a, a), (key_b, b)| {
        let primary = match query.sort {
            SortField::Id => a.id.cmp(&b.id),
            SortField::Name => key_a.cmp(key_b),
            SortField::Quantity => a.quantity.cmp(&b.quantity),
            SortField::CreatedAt => a.created_at.cmp(&b.created_at),
        };
        let primary = match query.order {
            SortOrder::Asc => primary,
            SortOrder::Desc => primary.reverse(),
        };
        // Tie-breaker id selalu menaik, termasuk saat desc; untuk sort
        // id sendiri primary sudah menentukan segalanya.
        if query.sort == SortField::Id {
            primary
        } else {
            primary.then_with(|| a.id.cmp(&b.id))
        }
    });

    let total = decorated.len() as u64;
    // page/per_page sudah tervalidasi >= 1; saturating supaya page
    // raksasa menghasilkan halaman kosong, bukan overflow/panic.
    let start = query
        .page
        .saturating_sub(1)
        .saturating_mul(query.per_page)
        .min(total);
    let page_items: Vec<Item> = decorated
        .into_iter()
        .skip(start as usize)
        .take(query.per_page as usize)
        .map(|(_, item)| (*item).clone())
        .collect();
    (page_items, total)
}

/// List item terpaginasi. `per_page` dibatasi `state.limits.max_per_page`
/// dari konfigurasi; melampauinya adalah error field query (400 di
/// handler), sama seperti error query lain.
pub(crate) async fn list(state: &AppState, query: &ListItemsQuery) -> ServiceResult<ListPage> {
    let max_per_page = state.limits.max_per_page as u64;
    if query.page == 0 {
        return Err(ServiceError::InvalidQueryField {
            field: "page",
            code: "INVALID_VALUE",
            message: "page must be a positive integer".to_string(),
        });
    }
    if query.per_page == 0 || query.per_page > max_per_page {
        return Err(ServiceError::InvalidQueryField {
            field: "per_page",
            code: "INVALID_VALUE",
            message: format!("per_page must be between 1 and {max_per_page}"),
        });
    }

    let store = state.items.read().await;
    let refs: Vec<&Item> = store.values().collect();
    let (items, total) = select_page(refs, query);
    Ok(ListPage {
        items,
        page: query.page,
        per_page: query.per_page,
        total,
    })
}

// ---------------------------------------------------------------------------
// Create / get / find / replace / patch / delete
// ---------------------------------------------------------------------------

/// Sisipkan item baru ke store. Kapasitas diperiksa sebelum
/// `allocate_id` dipanggil, jadi penolakan store-penuh tidak membakar id.
fn insert_created(
    store: &mut BTreeMap<u64, Item>,
    max_items: usize,
    now: u64,
    input: CreateItem,
    allocate_id: impl FnOnce() -> u64,
) -> ServiceResult<Item> {
    if store.len() >= max_items {
        return Err(ServiceError::StoreFull { max: max_items });
    }
    let id = allocate_id();
    let item = Item {
        id,
        name: input.name,
        description: input.description,
        quantity: input.quantity,
        tags: input.tags,
        created_at: now,
        updated_at: now,
    };
    // entry(): id bentrok (invariant alokasi rusak) error tanpa menimpa
    // item lama.
    match store.entry(id) {
        std::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(item.clone());
            Ok(item)
        }
        std::collections::btree_map::Entry::Occupied(_) => Err(ServiceError::Internal(format!(
            "allocated item id {id} already existed"
        ))),
    }
}

pub(crate) async fn create(state: &AppState, input: CreateItem) -> ServiceResult<Item> {
    let now = now_unix_secs()?;
    let max_items = state.limits.max_items;
    let mut store = state.items.write().await;
    insert_created(&mut store, max_items, now, input, || state.allocate_id())
}

/// Ambil satu item; tidak ada = [`ServiceError::NotFound`].
pub(crate) async fn get(state: &AppState, id: u64) -> ServiceResult<Item> {
    find(state, id).await.ok_or(ServiceError::NotFound(id))
}

/// Ambil satu item bila ada (untuk HEAD, yang membedakan sendiri
/// ada/tidak ada tanpa envelope error).
pub(crate) async fn find(state: &AppState, id: u64) -> Option<Item> {
    let store = state.items.read().await;
    store.get(&id).cloned()
}

fn replace_in(
    store: &mut BTreeMap<u64, Item>,
    id: u64,
    now: u64,
    input: ReplaceItem,
) -> ServiceResult<Item> {
    let existing = store.get_mut(&id).ok_or(ServiceError::NotFound(id))?;
    existing.name = input.name;
    existing.description = input.description;
    existing.quantity = input.quantity;
    existing.tags = input.tags;
    // id + created_at dipertahankan.
    existing.updated_at = next_updated_at(existing.updated_at, now);
    Ok(existing.clone())
}

/// Full replace atomik: field opsional yang hilang sudah menjadi
/// default/null di `input`.
pub(crate) async fn replace(state: &AppState, id: u64, input: ReplaceItem) -> ServiceResult<Item> {
    let now = now_unix_secs()?;
    let mut store = state.items.write().await;
    replace_in(&mut store, id, now, input)
}

fn patch_in(
    store: &mut BTreeMap<u64, Item>,
    id: u64,
    now: u64,
    input: PatchItem,
) -> ServiceResult<Item> {
    if input.name.is_none()
        && input.description.is_none()
        && input.quantity.is_none()
        && input.tags.is_none()
    {
        return Err(ServiceError::NoFields);
    }
    let existing = store.get_mut(&id).ok_or(ServiceError::NotFound(id))?;
    if let Some(name) = input.name {
        existing.name = name;
    }
    if let Some(description) = input.description {
        // Some(None) di sini = client mengirim null = clear deskripsi.
        existing.description = description;
    }
    if let Some(quantity) = input.quantity {
        existing.quantity = quantity;
    }
    if let Some(tags) = input.tags {
        existing.tags = tags;
    }
    existing.updated_at = next_updated_at(existing.updated_at, now);
    Ok(existing.clone())
}

/// Partial update atomik: hanya field yang hadir di `input` yang diubah,
/// semuanya di bawah satu write lock.
pub(crate) async fn patch(state: &AppState, id: u64, input: PatchItem) -> ServiceResult<Item> {
    let now = now_unix_secs()?;
    let mut store = state.items.write().await;
    patch_in(&mut store, id, now, input)
}

/// Hapus item dan kembalikan isinya; tidak ada = NotFound (termasuk
/// penghapusan kedua atas id yang sama — keputusan API yang
/// didokumentasikan di [`super`]).
pub(crate) async fn delete(state: &AppState, id: u64) -> ServiceResult<Item> {
    let mut store = state.items.write().await;
    store.remove(&id).ok_or(ServiceError::NotFound(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(
        id: u64,
        name: &str,
        description: Option<&str>,
        quantity: u32,
        tags: &[&str],
        created_at: u64,
    ) -> Item {
        Item {
            id,
            name: name.to_string(),
            description: description.map(str::to_string),
            quantity,
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            created_at,
            updated_at: created_at,
        }
    }

    fn ids(items: &[Item]) -> Vec<u64> {
        items.iter().map(|item| item.id).collect()
    }

    #[test]
    fn sort_quantity_and_created_at_with_id_tiebreaker_always_asc() {
        let items = [
            item(1, "a", None, 5, &[], 100),
            item(2, "b", None, 5, &[], 100),
            item(3, "c", None, 9, &[], 50),
            item(4, "d", None, 1, &[], 200),
        ];
        let refs: Vec<&Item> = items.iter().collect();

        // quantity desc: 9, lalu seri 5 dengan id menaik (1 sebelum 2
        // walau desc), lalu 1.
        let query = ListItemsQuery {
            sort: SortField::Quantity,
            order: SortOrder::Desc,
            ..ListItemsQuery::default()
        };
        let (page, total) = select_page(refs.clone(), &query);
        assert_eq!(total, 4);
        assert_eq!(ids(&page), vec![3, 1, 2, 4]);

        // created_at asc: 50, seri 100 id menaik, 200.
        let query = ListItemsQuery {
            sort: SortField::CreatedAt,
            order: SortOrder::Asc,
            ..ListItemsQuery::default()
        };
        let (page, _) = select_page(refs.clone(), &query);
        assert_eq!(ids(&page), vec![3, 1, 2, 4]);

        // created_at desc: 200, seri 100 tetap id menaik, 50.
        let query = ListItemsQuery {
            sort: SortField::CreatedAt,
            order: SortOrder::Desc,
            ..ListItemsQuery::default()
        };
        let (page, _) = select_page(refs.clone(), &query);
        assert_eq!(ids(&page), vec![4, 1, 2, 3]);

        // sort id desc membalik id itu sendiri.
        let query = ListItemsQuery {
            sort: SortField::Id,
            order: SortOrder::Desc,
            ..ListItemsQuery::default()
        };
        let (page, _) = select_page(refs, &query);
        assert_eq!(ids(&page), vec![4, 3, 2, 1]);
    }

    #[test]
    fn sort_name_desc_keeps_id_tiebreaker_asc() {
        let items = [
            item(1, "sama", None, 0, &[], 1),
            item(2, "SAMA", None, 0, &[], 1),
            item(3, "beda", None, 0, &[], 1),
        ];
        let query = ListItemsQuery {
            sort: SortField::Name,
            order: SortOrder::Desc,
            ..ListItemsQuery::default()
        };
        let (page, _) = select_page(items.iter().collect(), &query);
        assert_eq!(ids(&page), vec![1, 2, 3]);
    }

    #[test]
    fn tag_and_has_description_filters_combine_with_search() {
        let items = [
            item(1, "Kopi", Some("tubruk"), 1, &["Minuman"], 1),
            item(2, "Teh", None, 1, &["minuman", "panas"], 1),
            item(3, "Roti", Some("kopi susu"), 1, &["makanan"], 1),
        ];

        // Tag eksak case-insensitive: "minum" (substring) tidak cocok.
        let query = ListItemsQuery {
            tag: Some("MINUMAN".to_string()),
            ..ListItemsQuery::default()
        };
        let (page, total) = select_page(items.iter().collect(), &query);
        assert_eq!(total, 2);
        assert_eq!(ids(&page), vec![1, 2]);

        let query = ListItemsQuery {
            tag: Some("minum".to_string()),
            ..ListItemsQuery::default()
        };
        let (_, total) = select_page(items.iter().collect(), &query);
        assert_eq!(total, 0);

        let query = ListItemsQuery {
            has_description: Some(false),
            ..ListItemsQuery::default()
        };
        let (page, _) = select_page(items.iter().collect(), &query);
        assert_eq!(ids(&page), vec![2]);

        // search + tag + has_description digabung AND.
        let query = ListItemsQuery {
            search: Some("kopi".to_string()),
            tag: Some("minuman".to_string()),
            has_description: Some(true),
            ..ListItemsQuery::default()
        };
        let (page, total) = select_page(items.iter().collect(), &query);
        assert_eq!(total, 1);
        assert_eq!(ids(&page), vec![1]);
    }

    #[test]
    fn select_page_clones_only_the_requested_page() {
        let items: Vec<Item> = (1..=5).map(|id| item(id, "x", None, 0, &[], id)).collect();
        let query = ListItemsQuery {
            page: 2,
            per_page: 2,
            ..ListItemsQuery::default()
        };
        let (page, total) = select_page(items.iter().collect(), &query);
        assert_eq!(total, 5);
        assert_eq!(ids(&page), vec![3, 4]);

        let query = ListItemsQuery {
            page: u64::MAX,
            per_page: 20,
            ..ListItemsQuery::default()
        };
        let (page, total) = select_page(items.iter().collect(), &query);
        assert_eq!(total, 5);
        assert!(page.is_empty());
    }

    #[test]
    fn create_checks_capacity_before_allocating_id() {
        let mut store = BTreeMap::new();
        let input = |name: &str| CreateItem {
            name: name.to_string(),
            description: None,
            quantity: 0,
            tags: Vec::new(),
        };
        let first = insert_created(&mut store, 1, 100, input("a"), || 1).unwrap();
        assert_eq!(first.id, 1);
        assert_eq!(first.created_at, 100);
        assert_eq!(first.updated_at, 100);

        // Store penuh: allocate_id tidak boleh terpanggil.
        let result = insert_created(&mut store, 1, 101, input("b"), || {
            panic!("id must not be allocated when the store is full")
        });
        assert!(matches!(result, Err(ServiceError::StoreFull { max: 1 })));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn replace_and_patch_are_atomic_and_bump_updated_at() {
        let mut store = BTreeMap::new();
        store.insert(1, item(1, "A", Some("lama"), 9, &["x"], 100));

        // Replace dalam detik yang sama: updated_at tetap berubah,
        // created_at dipertahankan, field opsional hilang jadi default.
        let replaced = replace_in(
            &mut store,
            1,
            100,
            ReplaceItem {
                name: "B".to_string(),
                description: None,
                quantity: 0,
                tags: Vec::new(),
            },
        )
        .unwrap();
        assert_eq!(replaced.name, "B");
        assert_eq!(replaced.description, None);
        assert_eq!(replaced.created_at, 100);
        assert_eq!(replaced.updated_at, 101);

        // Patch sebagian + clear description, updated_at naik lagi walau
        // jam dinding masih 100.
        let patched = patch_in(
            &mut store,
            1,
            100,
            PatchItem {
                description: Some(Some("baru".to_string())),
                quantity: Some(2),
                ..PatchItem::default()
            },
        )
        .unwrap();
        assert_eq!(patched.name, "B");
        assert_eq!(patched.description.as_deref(), Some("baru"));
        assert_eq!(patched.updated_at, 102);

        let cleared = patch_in(
            &mut store,
            1,
            100,
            PatchItem {
                description: Some(None),
                ..PatchItem::default()
            },
        )
        .unwrap();
        assert_eq!(cleared.description, None);
        assert_eq!(cleared.quantity, 2);
        assert_eq!(cleared.updated_at, 103);

        // Patch kosong dan id tak dikenal.
        assert!(matches!(
            patch_in(&mut store, 1, 100, PatchItem::default()),
            Err(ServiceError::NoFields)
        ));
        assert!(matches!(
            patch_in(
                &mut store,
                999,
                100,
                PatchItem {
                    name: Some("X".to_string()),
                    ..PatchItem::default()
                },
            ),
            Err(ServiceError::NotFound(999))
        ));
    }
}
