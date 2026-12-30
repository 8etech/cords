use super::*;
use crate::attachment_blobs::{AttachmentBlobs, BlobError, LocalAttachmentBlobs};
use axum::{body::Bytes, routing::put};
use cords_protocol::{
    attachments::{
        ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1, AttachmentManifestV1,
        AttachmentUploadV1, ChunkLayout,
    },
    roles::Permission,
};
use uuid::Uuid;

pub(super) fn router() -> Router<Service> {
    Router::new()
        .route("/api/v1/attachments", post(reserve))
        .route("/api/v1/attachments/{object}", get(manifest).delete(cancel))
        .route("/api/v1/attachments/{object}/finalize", post(seal))
        .route(
            "/api/v1/attachments/{object}/{index}",
            put(submit).get(retrieve),
        )
        .layer(tower_http::limit::RequestBodyLimitLayer::new(262_160))
}

fn store(service: &Service) -> Result<Arc<LocalAttachmentBlobs>> {
    service.0.attachment_blobs.clone().ok_or_else(denied)
}

pub(super) fn require_format(headers: &HeaderMap) -> Result<()> {
    if headers
        .get_all(ATTACHMENT_FEATURE_HEADER)
        .iter()
        .map(|value| value.as_bytes())
        .eq([ATTACHMENT_FORMAT_HEADER_V1.as_bytes()])
    {
        return Ok(());
    }
    Err(ApiError(
        StatusCode::UPGRADE_REQUIRED,
        "CORDS_ATTACHMENT_FORMAT_REQUIRED",
    ))
}

fn storage_error(error: BlobError) -> ApiError {
    match error {
        BlobError::InvalidChunk => bad(),
        BlobError::Conflict => conflict(),
        BlobError::Storage(error) if error.kind() == std::io::ErrorKind::NotFound => {
            ApiError(StatusCode::NOT_FOUND, "CORDS_ATTACHMENT_CHUNK_MISSING")
        }
        BlobError::Storage(_) => unavailable(),
    }
}

fn unavailable() -> ApiError {
    ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        "CORDS_ATTACHMENT_STORAGE_UNAVAILABLE",
    )
}

async fn check_send(
    service: &Service,
    tx: &mut Tx<'_>,
    headers: &HeaderMap,
    member: &Signed<Membership>,
    route: &str,
) -> Result<()> {
    service.authorize_session(tx, headers, member).await?;
    service
        .require_current_policy(tx, &member.value, Permission::SendMessages, Some(route))
        .await?;
    let locked: bool = sqlx::query_scalar(
        "SELECT locked_down FROM server_owner_control WHERE singleton=TRUE FOR SHARE",
    )
    .fetch_one(&mut **tx)
    .await?;
    if locked {
        return Err(ApiError(StatusCode::CONFLICT, "OWNER_RECOVERY_REQUIRED"));
    }
    let channel = sqlx::query(
        "SELECT retired, confidentiality_mode='public' OR EXISTS (
            SELECT 1 FROM channel_members
            WHERE channel_id=channels.id AND device_id=$2 AND active AND delivery_active
        ) AS admitted FROM channels WHERE id=$1 FOR SHARE",
    )
    .bind(route)
    .bind(&member.value.device_id)
    .fetch_one(&mut **tx)
    .await?;
    if channel.try_get::<bool, _>("retired")? {
        return Err(ApiError(StatusCode::CONFLICT, "CHANNEL_RETIRED"));
    }
    if !channel.try_get::<bool, _>("admitted")? {
        return Err(denied());
    }
    Ok(())
}

async fn authorize_file(
    s: &Service,
    tx: &mut Tx<'_>,
    headers: &HeaderMap,
    member: &Signed<Membership>,
    route: &str,
    write: bool,
) -> Result<i64> {
    #[cfg(any(test, feature = "direct-pilot"))]
    {
        if write {
            s.authorize_mutation(tx, headers, member, None).await?;
        } else {
            s.authorize_session(tx, headers, member).await?;
        }
        super::direct::require_direct_policy(s, tx, &member.value).await?;
        super::direct::file_access(s, tx, &member.value, route).await
    }
    #[cfg(not(any(test, feature = "direct-pilot")))]
    {
        let _ = (s, tx, headers, member, route, write);
        Err(denied())
    }
}
async fn reserve(
    State(service): State<Service>,
    headers: HeaderMap,
    Json(upload): Json<AttachmentUploadV1>,
) -> Result<Json<AttachmentManifestV1>> {
    require_format(&headers)?;
    store(&service)?;
    if upload.server_id != service.0.identity.server_id() {
        return Err(denied());
    }
    upload.layout().ok_or_else(bad)?;
    let route = upload.route_id.to_string();
    let member = service.authenticate(&headers, "channel.write").await?;
    let dm = cfg!(any(test, feature = "direct-pilot"))
        && sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM direct_pairs WHERE id=$1)")
            .bind(&route)
            .fetch_one(service.0.store.pool())
            .await?;
    if !dm {
        service.route_access(&route, &member.value, false).await?;
    }
    let mut tx = service.0.store.pool().begin().await?;
    if dm {
        authorize_file(&service, &mut tx, &headers, &member, &route, true).await?;
    } else {
        check_send(&service, &mut tx, &headers, &member, &route).await?;
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('attachment-reservation-quota',0))")
        .execute(&mut *tx)
        .await?;
    let upload_id = upload.upload_id.to_string();
    let existing = sqlx::query("SELECT object_id::text,coalesce(route_id,direct_id) AS route_id,direct_id IS NOT NULL AS dm,ciphertext_len,expires_at,cancelled,associated_at FROM attachment_reservations WHERE uploader_device_id=$1 AND upload_id=$2::text::uuid")
        .bind(&member.value.device_id).bind(&upload_id).fetch_optional(&mut *tx).await?;
    let clock = int(now()?)?;
    let object_id = if let Some(row) = existing {
        if row.try_get::<bool, _>("dm")? != dm
            || row.try_get::<String, _>("route_id")? != route
            || row.try_get::<i64, _>("ciphertext_len")? != int(upload.ciphertext_len)?
            || row.try_get::<bool, _>("cancelled")?
            || (row.try_get::<Option<i64>, _>("associated_at")?.is_none()
                && row.try_get::<i64, _>("expires_at")? <= clock)
        {
            return Err(conflict());
        }
        row.try_get::<String, _>("object_id")?
            .parse()
            .map_err(|_| unavailable())?
    } else {
        // A cancelled or expired tiny upload still consumes a row and may
        // own an entire directory. Charge staging slots until GC commits,
        // separately from byte quotas and currently usable upload slots.
        let usage = sqlx::query(
            "SELECT COALESCE(sum(a.ciphertext_len),0)::bigint AS server_bytes,
             COALESCE(sum(a.ciphertext_len) FILTER (WHERE d.account_id=$1),0)::bigint AS account_bytes,
             count(*) FILTER (WHERE d.account_id=$1 AND a.associated_at IS NULL AND NOT a.cancelled AND a.expires_at>$2) AS open,
             count(*) FILTER (WHERE d.account_id=$1 AND a.event_sequence IS NULL AND a.direct_frame IS NULL) AS account_staged,
             count(*) FILTER (WHERE a.event_sequence IS NULL AND a.direct_frame IS NULL) AS server_staged
             FROM attachment_reservations a JOIN device_contacts d ON d.device_id=a.uploader_device_id",
        )
        .bind(&member.value.account_id)
        .bind(clock)
        .fetch_one(&mut *tx)
        .await?;
        let size = int(upload.ciphertext_len)?;
        if usage.try_get::<i64, _>("account_bytes")? + size > 1024_i64.pow(3)
            || usage.try_get::<i64, _>("server_bytes")? + size > 20 * 1024_i64.pow(3)
            || usage.try_get::<i64, _>("open")? >= 8
            || usage.try_get::<i64, _>("account_staged")? >= 128
            || usage.try_get::<i64, _>("server_staged")? >= 4096
        {
            return Err(ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                "CORDS_ATTACHMENT_QUOTA",
            ));
        }
        let object = Uuid::now_v7();
        sqlx::query("INSERT INTO attachment_reservations (object_id,upload_id,route_id,direct_id,uploader_device_id,format,ciphertext_len,created_at,expires_at) VALUES ($1::text::uuid,$2::text::uuid,CASE WHEN $7 THEN NULL ELSE $3 END,CASE WHEN $7 THEN $3 ELSE NULL END,$4,1,$5,$6,$6+86400)")
            .bind(object.to_string()).bind(&upload_id).bind(&route).bind(&member.value.device_id).bind(size).bind(clock).bind(dm).execute(&mut *tx).await?;
        object
    };
    tx.commit().await?;
    Ok(Json(AttachmentManifestV1 { object_id, upload }))
}

async fn route_for(service: &Service, object: Uuid) -> Result<(String, bool)> {
    sqlx::query_as(
        "SELECT coalesce(route_id,direct_id),direct_id IS NOT NULL FROM attachment_reservations WHERE object_id=$1::text::uuid",
    )
    .bind(object.to_string())
    .fetch_optional(service.0.store.pool())
    .await?
    .ok_or_else(denied)
}

async fn writable(
    service: &Service,
    headers: &HeaderMap,
    object: Uuid,
) -> Result<(Tx<'static>, ChunkLayout, bool)> {
    let member = service.authenticate(headers, "channel.write").await?;
    let (route, dm) = route_for(service, object).await?;
    if !dm {
        service.route_access(&route, &member.value, false).await?;
    }
    let mut tx = service.0.store.pool().begin().await?;
    if dm {
        authorize_file(service, &mut tx, headers, &member, &route, true).await?;
    } else {
        check_send(service, &mut tx, headers, &member, &route).await?;
    }
    let row = sqlx::query("SELECT ciphertext_len,sealed_at FROM attachment_reservations WHERE object_id=$1::text::uuid AND coalesce(route_id,direct_id)=$2 AND uploader_device_id=$3 AND NOT cancelled AND associated_at IS NULL AND expires_at>$4 FOR UPDATE")
        .bind(object.to_string()).bind(route).bind(&member.value.device_id).bind(int(now()?)?)
        .fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
    let layout = ChunkLayout::from_ciphertext_len(uint(row.try_get("ciphertext_len")?)?)
        .ok_or_else(unavailable)?;
    Ok((
        tx,
        layout,
        row.try_get::<Option<i64>, _>("sealed_at")?.is_some(),
    ))
}

async fn submit(
    State(service): State<Service>,
    headers: HeaderMap,
    Path((object, index)): Path<(Uuid, u64)>,
    bytes: Bytes,
) -> Result<StatusCode> {
    require_format(&headers)?;
    let blobs = store(&service)?;
    let (tx, layout, sealed) = writable(&service, &headers, object).await?;
    // Move the transaction with the disk operation so connection cancellation
    // cannot release its authorization and reservation locks mid-write.
    let tx = tokio::task::spawn_blocking(move || {
        if sealed {
            if blobs.read(object, layout, index).map_err(storage_error)? != bytes.as_ref() {
                return Err(conflict());
            }
        } else {
            blobs
                .put(object, layout, index, &bytes)
                .map_err(storage_error)?;
        }
        Ok::<_, ApiError>(tx)
    })
    .await
    .map_err(|_| unavailable())??;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn seal(
    State(service): State<Service>,
    headers: HeaderMap,
    Path(object): Path<Uuid>,
) -> Result<StatusCode> {
    require_format(&headers)?;
    let blobs = store(&service)?;
    let (tx, layout, sealed) = writable(&service, &headers, object).await?;
    let mut tx = tokio::task::spawn_blocking(move || {
        for index in 0..layout.chunk_count() {
            blobs.read(object, layout, index).map_err(storage_error)?;
        }
        Ok::<_, ApiError>(tx)
    })
    .await
    .map_err(|_| unavailable())??;
    if !sealed {
        sqlx::query(
            "UPDATE attachment_reservations SET sealed_at=$2 WHERE object_id=$1::text::uuid",
        )
        .bind(object.to_string())
        .bind(int(now()?)?)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel(
    State(service): State<Service>,
    headers: HeaderMap,
    Path(object): Path<Uuid>,
) -> Result<StatusCode> {
    require_format(&headers)?;
    store(&service)?;
    let (mut tx, _, _) = writable(&service, &headers, object).await?;
    sqlx::query("UPDATE attachment_reservations SET cancelled=TRUE WHERE object_id=$1::text::uuid")
        .bind(object.to_string())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn readable(
    service: &Service,
    headers: &HeaderMap,
    object: Uuid,
) -> Result<(Tx<'static>, AttachmentManifestV1)> {
    let member = service.authenticate(headers, "channel.read").await?;
    let (route, dm) = route_for(service, object).await?;
    if !dm {
        service.route_access(&route, &member.value, false).await?;
    }
    let mut tx = service.0.store.pool().begin().await?;
    let row = if dm {
        let joined = authorize_file(service, &mut tx, headers, &member, &route, false).await?;
        sqlx::query("SELECT upload_id::text,ciphertext_len FROM attachment_reservations WHERE object_id=$1::text::uuid AND direct_id=$2 AND direct_frame>$3 AND NOT cancelled FOR SHARE")
            .bind(object.to_string()).bind(&route).bind(joined).fetch_optional(&mut *tx).await?.ok_or_else(denied)?
    } else {
        service.authorize_session(&mut tx, headers, &member).await?;
        service
            .require_current_policy(
                &mut tx,
                &member.value,
                Permission::ReadMessages,
                Some(&route),
            )
            .await?;
        sqlx::query("SELECT id FROM channels WHERE id=$1 FOR SHARE")
            .bind(&route)
            .fetch_one(&mut *tx)
            .await?;
        let row = sqlx::query("SELECT a.upload_id::text,a.ciphertext_len FROM attachment_reservations a JOIN channels c ON c.id=a.route_id WHERE a.object_id=$1::text::uuid AND a.route_id=$2 AND a.event_sequence IS NOT NULL AND NOT a.cancelled AND (c.confidentiality_mode='public' OR EXISTS(SELECT 1 FROM channel_members m WHERE m.channel_id=c.id AND m.device_id=$3 AND m.active AND m.delivery_active AND a.event_sequence>m.joined_sequence)) FOR SHARE OF a")
        .bind(object.to_string()).bind(&route).bind(&member.value.device_id)
        .fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
        row
    };
    let upload = AttachmentUploadV1 {
        format: 1,
        server_id: service.0.identity.server_id(),
        route_id: route.parse().map_err(|_| unavailable())?,
        upload_id: row
            .try_get::<String, _>("upload_id")?
            .parse()
            .map_err(|_| unavailable())?,
        ciphertext_len: uint(row.try_get("ciphertext_len")?)?,
    };
    Ok((
        tx,
        AttachmentManifestV1 {
            object_id: object,
            upload,
        },
    ))
}

async fn manifest(
    State(service): State<Service>,
    headers: HeaderMap,
    Path(object): Path<Uuid>,
) -> Result<Json<AttachmentManifestV1>> {
    require_format(&headers)?;
    store(&service)?;
    let (tx, metadata) = readable(&service, &headers, object).await?;
    tx.commit().await?;
    Ok(Json(metadata))
}

async fn retrieve(
    State(service): State<Service>,
    headers: HeaderMap,
    Path((object, index)): Path<(Uuid, u64)>,
) -> Result<Response> {
    require_format(&headers)?;
    let blobs = store(&service)?;
    let (tx, metadata) = readable(&service, &headers, object).await?;
    let layout = metadata.upload.layout().ok_or_else(unavailable)?;
    let (tx, bytes) = tokio::task::spawn_blocking(move || {
        let bytes = blobs.read(object, layout, index).map_err(storage_error)?;
        Ok::<_, ApiError>((tx, bytes))
    })
    .await
    .map_err(|_| unavailable())??;
    tx.commit().await?;
    Ok((
        [
            ("content-type", "application/octet-stream"),
            ("cache-control", "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

pub(super) async fn associate(
    service: &Service,
    tx: &mut Tx<'_>,
    member: &Membership,
    event: &RouteEvent,
) -> Result<()> {
    let references = &event.envelope.attachment_references;
    if references.is_empty() {
        return Ok(());
    }
    store(service)?;
    if references.len() > 8 {
        return Err(bad());
    }
    let clock = int(now()?)?;
    for reference in references {
        if reference.server_id != service.0.identity.server_id() {
            return Err(denied());
        }
        let count = sqlx::query("UPDATE attachment_reservations SET associated_at=$4,event_sequence=$5 WHERE object_id=$1::text::uuid AND route_id=$2 AND uploader_device_id=$3 AND sealed_at IS NOT NULL AND associated_at IS NULL AND NOT cancelled AND expires_at>$4")
            .bind(reference.object_id.to_string()).bind(&event.envelope.route_id).bind(&member.device_id)
            .bind(clock).bind(int(event.server_sequence)?).execute(&mut **tx).await?.rows_affected();
        if count != 1 {
            return Err(denied());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) async fn collect(service: &Service) -> Result<()> {
    collect_batch(service, &mut None).await
}

// Advance past failed removals, including across ticks. A bad directory must
// remain charged but must not pin the entire reclamation queue behind it.
pub(super) async fn collect_batch(
    service: &Service,
    cursor: &mut Option<(i64, String)>,
) -> Result<()> {
    let blobs = store(service)?;
    let mut failure = None;
    let cutoff = int(now()?)?;
    for _ in 0..16 {
        let mut tx = service.0.store.pool().begin().await?;
        let row: Option<(i64, String)> = sqlx::query_as(
            "SELECT expires_at, object_id::text FROM attachment_reservations
             WHERE event_sequence IS NULL AND direct_frame IS NULL AND (cancelled OR associated_at IS NOT NULL OR expires_at <= $1)
             AND ($2::bigint IS NULL OR (expires_at, object_id) > ($2, $3::text::uuid))
             ORDER BY expires_at, attachment_reservations.object_id LIMIT 1 FOR UPDATE SKIP LOCKED",
        )
        .bind(cutoff)
        .bind(cursor.as_ref().map(|v| v.0))
        .bind(cursor.as_ref().map(|v| &v.1))
        .fetch_optional(&mut *tx)
        .await?;
        let Some((expiry, id)) = row else {
            *cursor = None;
            break;
        };
        let object: Uuid = id.parse().map_err(|_| unavailable())?;
        let blobs = blobs.clone();
        // Keep the reservation lock even if the async waiter goes away.
        let (mut tx, removal) =
            tokio::task::spawn_blocking(move || (tx, blobs.remove_object(object)))
                .await
                .map_err(|_| unavailable())?;
        if let Err(error) = removal {
            failure.get_or_insert_with(|| storage_error(error));
            tx.rollback().await?;
            *cursor = Some((expiry, id));
        } else {
            sqlx::query("DELETE FROM attachment_reservations WHERE object_id=$1::text::uuid")
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        }
    }
    failure.map_or(Ok(()), Err)
}
