//! Приватное объектное хранилище (P4-T2).
//!
//! Аудио пользователей кладётся в S3-совместимое хранилище (MinIO в dev,
//! `deploy/compose.yaml`) и оттуда никогда не отдаётся по публичной ссылке:
//! у трейта [`ObjectStore`] намеренно нет ни метода выставления ACL, ни метода
//! построения публичного адреса — только `put`/`get`/`head` по приватному ключу.
//! Доступ к объекту возможен лишь через сервис, знающий бакет и креденшелы.
//!
//! Хранилище подаётся зависимостью: HTTP-слой держит `Arc<dyn ObjectStore>` в
//! состоянии, а испытания — [`InMemoryStore`] (живой MinIO им не нужен).
//!
//! Слой намеренно тонкий: он не знает ни про Telegram, ни про БД — только
//! ключ, байты и content-type.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::config::Config;

pub mod s3;

/// Метаданные объекта в хранилище (ответ `head`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectMeta {
    /// Размер объекта в байтах.
    pub size_bytes: u64,
    /// Content-Type, сохранённый при записи.
    pub content_type: Option<String>,
}

/// Отказ обращения к хранилищу.
///
/// Тексты короткие и без деталей: подробности (ответ S3, адрес) уходят в лог
/// на границе модуля, наружу — только категория.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// Объекта по ключу нет.
    #[error("объект не найден")]
    NotFound,
    /// Объект больше допустимого (защита от неожиданно большого тела).
    #[error("объект слишком велик")]
    TooLarge,
    /// Хранилище недоступно или вернуло отказ.
    #[error("хранилище недоступно")]
    Unavailable,
    /// Внутренняя ошибка без публичных деталей.
    #[error("внутренняя ошибка хранилища")]
    Internal,
}

/// Будущее операции хранилища (трейт объект-безопасен для `Arc<dyn ObjectStore>`).
pub type StorageFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StorageError>> + Send + 'a>>;

/// Приватное ключ-значение объектного хранилища.
///
/// Реализации обязаны класть объект **приватно**: ни `put`, ни сама реализация
/// не выставляют публичный доступ (ACL `public-read`/`public-write`), и у
/// трейта нет метода, который такое позволил бы.
pub trait ObjectStore: Send + Sync {
    /// Положить объект по ключу. Публичный доступ не выставляется.
    fn put(&self, key: String, body: Vec<u8>, content_type: String) -> StorageFuture<'_, ()>;
    /// Прочитать объект по ключу.
    fn get(&self, key: String) -> StorageFuture<'_, Vec<u8>>;
    /// Метаданные объекта или `None`, если объекта нет.
    fn head(&self, key: String) -> StorageFuture<'_, Option<ObjectMeta>>;
    /// Удалить объект по ключу.
    ///
    /// Операция **идемпотентна**: отсутствие объекта — не отказ (`Ok(())`).
    /// Так требует удаление данных по требованию субъекта (P8-T1): повтор задачи
    /// после сбоя посередине не должен падать на уже удалённом ключе, иначе
    /// удаление пользователя никогда не завершится.
    fn delete(&self, key: String) -> StorageFuture<'_, ()>;
}

/// Хранилище в памяти: испытаниям S3-стенд не нужен.
///
/// Считает записи ([`InMemoryStore::puts`]) и отдаёт записанные ключи
/// ([`InMemoryStore::keys`]) — по ним проверяются лимиты («отказ без записи»)
/// и форма ключа (path traversal). Публичный доступ не поддерживается: объекты
/// доступны только по ключу, а не по ссылке.
#[derive(Debug, Default)]
pub struct InMemoryStore {
    objects: Mutex<HashMap<String, StoredObject>>,
    puts: AtomicU64,
    deletes: AtomicU64,
    fail_puts: AtomicBool,
}

/// Объект в [`InMemoryStore`]: байты и content-type записи.
#[derive(Debug, Clone)]
struct StoredObject {
    body: Vec<u8>,
    content_type: String,
}

impl InMemoryStore {
    /// Пустое хранилище.
    pub fn new() -> Self {
        Self::default()
    }

    /// Сколько объектов записано (включая перезаписи по тому же ключу).
    pub fn puts(&self) -> u64 {
        self.puts.load(Ordering::SeqCst)
    }

    /// Сколько раз вызывалось удаление (включая удаление отсутствующего ключа).
    pub fn deletes(&self) -> u64 {
        self.deletes.load(Ordering::SeqCst)
    }

    /// Заставить `put` падать — проверка ветки отказа хранилища.
    pub fn set_fail_puts(&self, fail: bool) {
        self.fail_puts.store(fail, Ordering::SeqCst);
    }

    /// Ключи записанных объектов (порядок не определён).
    pub fn keys(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }

    /// Байты объекта по ключу.
    pub fn bytes(&self, key: &str) -> Option<Vec<u8>> {
        self.lock().get(key).map(|object| object.body.clone())
    }

    /// Есть ли объект по ключу.
    pub fn contains(&self, key: &str) -> bool {
        self.lock().contains_key(key)
    }

    /// Мьютекс без паники: отравление (паника под замком) не должно валить
    /// приём — данные в хранилище-заглушке не портят инвариантов.
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, StoredObject>> {
        self.objects.lock().unwrap_or_else(|err| err.into_inner())
    }
}

impl ObjectStore for InMemoryStore {
    fn put(&self, key: String, body: Vec<u8>, content_type: String) -> StorageFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_puts.load(Ordering::SeqCst) {
                return Err(StorageError::Unavailable);
            }
            self.puts.fetch_add(1, Ordering::SeqCst);
            self.lock().insert(key, StoredObject { body, content_type });
            Ok(())
        })
    }

    fn get(&self, key: String) -> StorageFuture<'_, Vec<u8>> {
        Box::pin(async move {
            match self.lock().get(&key) {
                Some(object) => Ok(object.body.clone()),
                None => Err(StorageError::NotFound),
            }
        })
    }

    fn head(&self, key: String) -> StorageFuture<'_, Option<ObjectMeta>> {
        Box::pin(async move {
            Ok(self.lock().get(&key).map(|object| ObjectMeta {
                size_bytes: object.body.len() as u64,
                content_type: Some(object.content_type.clone()),
            }))
        })
    }

    fn delete(&self, key: String) -> StorageFuture<'_, ()> {
        Box::pin(async move {
            // Отсутствие ключа — не отказ: удаление идемпотентно (см. трейт).
            self.lock().remove(&key);
            self.deletes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

/// Конфигурация S3-хранилища, собранная из общего [`Config`].
///
/// Креденшелы сюда не входят: они читаются из окружения
/// (`AWS_ACCESS_KEY_ID`/`AWS_SECRET_ACCESS_KEY`) внутри [`s3::S3Store`] и в
/// конфигурации/логах не хранятся.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Config {
    /// Адрес S3-совместимого API (MinIO), например `http://minio:9000`.
    pub endpoint_url: String,
    /// Регион (MinIO игнорирует значение, но подпись его требует).
    pub region: String,
    /// Имя приватного бакета.
    pub bucket: String,
}

impl S3Config {
    /// Собрать конфигурацию хранилища из общего конфига.
    ///
    /// `None` — объектное хранилище не сконфигурировано (не задан адрес или
    /// бакет): приём аудио тогда недоступен, и это видно в логе при старте.
    pub fn from_config(config: &Config) -> Option<Self> {
        match (
            config.s3_endpoint_url.as_deref(),
            config.s3_bucket.as_deref(),
        ) {
            (Some(endpoint), Some(bucket)) => Some(Self {
                endpoint_url: endpoint.to_owned(),
                region: config.s3_region.clone(),
                bucket: bucket.to_owned(),
            }),
            (None, None) => None,
            (endpoint, bucket) => {
                tracing::warn!(
                    endpoint_set = endpoint.is_some(),
                    bucket_set = bucket.is_some(),
                    "storage: задан только один из S3_ENDPOINT_URL/S3_BUCKET — хранилище выключено"
                );
                None
            }
        }
    }
}

/// Собрать приватное хранилище по конфигурации сервиса.
///
/// `None` — хранилище не сконфигурировано или клиент не собрался (детали в
/// логе). Вызывается при старте сервиса; на горячем пути конфигурация не нужна.
pub fn from_config(config: &Config) -> Option<Arc<dyn ObjectStore>> {
    let s3 = S3Config::from_config(config)?;
    match s3::S3Store::new(&s3) {
        Ok(store) => {
            tracing::info!(bucket = %s3.bucket, "storage: S3-хранилище подключено");
            Some(Arc::new(store))
        }
        Err(err) => {
            tracing::error!(error = %err, "storage: S3-клиент не собрался");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;

    fn config(args: &[&str]) -> Config {
        Config::parse_from(args)
    }

    #[test]
    fn in_memory_store_round_trips_and_counts_puts() {
        let store = InMemoryStore::new();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("рантайм для испытания");

        runtime.block_on(async {
            store
                .put("k".to_owned(), b"body".to_vec(), "audio/ogg".to_owned())
                .await
                .expect("запись проходит");
            assert_eq!(store.puts(), 1);
            assert_eq!(
                store.get("k".to_owned()).await.expect("чтение"),
                b"body".to_vec()
            );
            let meta = store
                .head("k".to_owned())
                .await
                .expect("head без отказа")
                .expect("объект есть");
            assert_eq!(meta.size_bytes, 4);
            assert_eq!(meta.content_type.as_deref(), Some("audio/ogg"));
            assert!(store.head("нет".to_owned()).await.expect("head").is_none());
            assert!(matches!(
                store.get("нет".to_owned()).await,
                Err(StorageError::NotFound)
            ));
        });
    }

    #[test]
    fn in_memory_store_can_fail_puts() {
        let store = InMemoryStore::new();
        store.set_fail_puts(true);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("рантайм для испытания");
        runtime.block_on(async {
            assert!(matches!(
                store
                    .put("k".to_owned(), Vec::new(), "audio/ogg".to_owned())
                    .await,
                Err(StorageError::Unavailable)
            ));
            assert_eq!(store.puts(), 0, "неудачная запись не считается");
        });
    }

    #[test]
    fn storage_is_disabled_without_endpoint_or_bucket() {
        let bare = config(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert!(S3Config::from_config(&bare).is_none());
        assert!(from_config(&bare).is_none());

        let only_endpoint = config(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--s3-endpoint-url",
            "http://minio:9000",
        ]);
        assert!(
            S3Config::from_config(&only_endpoint).is_none(),
            "адрес без бакета не включает хранилище"
        );
    }

    #[test]
    fn s3_config_reads_endpoint_region_and_bucket() {
        let cfg = config(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--s3-endpoint-url",
            "http://minio:9000",
            "--s3-region",
            "us-east-1",
            "--s3-bucket",
            "plannir-audio",
        ]);
        let s3 = S3Config::from_config(&cfg).expect("хранилище сконфигурировано");
        assert_eq!(s3.endpoint_url, "http://minio:9000");
        assert_eq!(s3.region, "us-east-1");
        assert_eq!(s3.bucket, "plannir-audio");
    }
}
