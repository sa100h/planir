//! S3-совместимое приватное объектное хранилище (P4-T2) на `aws-sdk-s3`.
//!
//! Настроено под MinIO из `deploy/compose.yaml`: адрес API задаётся явно
//! (`endpoint_url`), адресация — path-style (`force_path_style(true)`), что
//! обязательно для MinIO без DNS-имени бакета. Креденшелы берутся **из
//! окружения** (`AWS_ACCESS_KEY_ID`/`AWS_SECRET_ACCESS_KEY`) и нигде не
//! логируются и не попадают в конфигурацию (§12 ТЗ).
//!
//! Объекты кладутся **приватно**: `put_object` не выставляет ACL и не строит
//! публичных ссылок, поэтому доступ возможен только через сам сервис.

use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use aws_sdk_s3::primitives::ByteStream;

use super::{ObjectMeta, ObjectStore, S3Config, StorageError, StorageFuture};

/// Объектное хранилище поверх `aws-sdk-s3`.
pub struct S3Store {
    client: aws_sdk_s3::Client,
    bucket: String,
}

impl S3Store {
    /// Собрать клиент по конфигурации.
    ///
    /// # Ошибки
    /// Детерминированных отказов сборки нет; `Result` оставлен на случай
    /// проверок конфигурации в будущем и для общего вида фабрики.
    pub fn new(config: &S3Config) -> Result<Self, StorageError> {
        let mut builder = aws_sdk_s3::config::Builder::new()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new(config.region.clone()))
            .endpoint_url(config.endpoint_url.clone())
            // MinIO без DNS-зоны: адресация вида /bucket/key, а не bucket.host.
            .force_path_style(true);

        if let (Ok(access), Ok(secret)) = (
            std::env::var("AWS_ACCESS_KEY_ID"),
            std::env::var("AWS_SECRET_ACCESS_KEY"),
        ) {
            builder = builder.credentials_provider(Credentials::new(
                access,
                secret,
                None,
                None,
                "plannir-env",
            ));
        }

        Ok(Self {
            client: aws_sdk_s3::Client::from_conf(builder.build()),
            bucket: config.bucket.clone(),
        })
    }

    /// Имя бакета (для логов и испытаний).
    pub fn bucket(&self) -> &str {
        &self.bucket
    }
}

impl ObjectStore for S3Store {
    fn put(&self, key: String, body: Vec<u8>, content_type: String) -> StorageFuture<'_, ()> {
        Box::pin(async move {
            // ACL не выставляется: объект приватный по умолчанию.
            self.client
                .put_object()
                .bucket(self.bucket.clone())
                .key(key)
                .content_type(content_type)
                .body(ByteStream::from(body))
                .send()
                .await
                .map_err(|err| {
                    tracing::error!(
                        status = err.raw_response().map(|raw| raw.status().as_u16()),
                        "s3: put_object не выполнен"
                    );
                    StorageError::Unavailable
                })?;
            Ok(())
        })
    }

    fn get(&self, key: String) -> StorageFuture<'_, Vec<u8>> {
        Box::pin(async move {
            let output = self
                .client
                .get_object()
                .bucket(self.bucket.clone())
                .key(key)
                .send()
                .await
                .map_err(|err| {
                    if err
                        .as_service_error()
                        .is_some_and(|service| service.is_no_such_key())
                    {
                        return StorageError::NotFound;
                    }
                    tracing::error!(
                        status = err.raw_response().map(|raw| raw.status().as_u16()),
                        "s3: get_object не выполнен"
                    );
                    StorageError::Unavailable
                })?;

            let bytes = output.body.collect().await.map_err(|err| {
                tracing::error!(error = %err, "s3: тело объекта не прочитано");
                StorageError::Internal
            })?;
            Ok(bytes.into_bytes().to_vec())
        })
    }

    fn head(&self, key: String) -> StorageFuture<'_, Option<ObjectMeta>> {
        Box::pin(async move {
            match self
                .client
                .head_object()
                .bucket(self.bucket.clone())
                .key(key)
                .send()
                .await
            {
                Ok(output) => Ok(Some(ObjectMeta {
                    size_bytes: output.content_length().unwrap_or_default().max(0) as u64,
                    content_type: output.content_type().map(str::to_owned),
                })),
                Err(err)
                    if err
                        .as_service_error()
                        .is_some_and(|service| service.is_not_found()) =>
                {
                    Ok(None)
                }
                Err(err) => {
                    tracing::error!(
                        status = err.raw_response().map(|raw| raw.status().as_u16()),
                        "s3: head_object не выполнен"
                    );
                    Err(StorageError::Unavailable)
                }
            }
        })
    }

    fn delete(&self, key: String) -> StorageFuture<'_, ()> {
        Box::pin(async move {
            // S3 отвечает 204 и на отсутствующий ключ — идемпотентность
            // удаления обеспечивает сам протокол (см. трейт `ObjectStore`).
            self.client
                .delete_object()
                .bucket(self.bucket.clone())
                .key(key)
                .send()
                .await
                .map_err(|err| {
                    tracing::error!(
                        status = err.raw_response().map(|raw| raw.status().as_u16()),
                        "s3: delete_object не выполнен"
                    );
                    StorageError::Unavailable
                })?;
            Ok(())
        })
    }
}
