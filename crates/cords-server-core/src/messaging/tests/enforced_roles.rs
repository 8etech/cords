//! Current-policy enforcement, upgrade and native-client acceptance.
mod desktop;
use super::*;
use cords_protocol::roles::{Permission, Role, RoleChange, RoleChangeRequest};

async fn remove_default_permission(
    service: &Service,
    owner: &Session,
    permission: Permission,
) -> Result<()> {
    let catalog = roles::catalog(State(service.clone()), headers(owner)?)
        .await?
        .0
        .value;
    let mut role = catalog
        .roles
        .into_iter()
        .find(|role| role.id == cords_protocol::roles::DEFAULT_ROLE)
        .context("default role")?;
    assert!(role.permissions.remove(&permission));
    change(
        service,
        owner,
        request(
            i64::try_from(catalog.revision)?,
            RoleChange::PutRole { role },
        ),
    )
    .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn contact_and_key_package_operations_observe_current_policy() -> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let member_id = Identity::generate(now()?)?;
    let crypto = ConversationCrypto::new(member_id.authorization.value.device_id.clone())?;
    let member = join(
        &service,
        &member_id,
        member_id.contact(&crypto.public_key())?,
    )
    .await?;
    activate_candidate(&service).await?;
    let package = KeyPackageUpload {
        key_package: encode(crypto.key_package()?),
        idempotency_key: id(),
    };
    let published = upload_package(
        State(service.clone()),
        headers(&member)?,
        Json(package.clone()),
    )
    .await?
    .0;
    assert_eq!(published, hash(decode(&package.key_package)?));
    assert_eq!(
        packages(
            State(service.clone()),
            headers(&member)?,
            Path(member.membership.value.account_id.clone())
        )
        .await?
        .0
        .len(),
        1
    );
    assert_eq!(
        members(
            State(service.clone()),
            headers(&member)?,
            Query(MembershipPage::default())
        )
        .await?
        .0
        .len(),
        2
    );
    remove_default_permission(&service, &owner, Permission::PublishKeyPackage).await?;
    // An old credential and a known successful idempotency key cannot bypass a
    // permission revoked after publication. No additional package is persisted.
    assert_eq!(
        upload_package(State(service.clone()), headers(&member)?, Json(package))
            .await
            .err()
            .context("publication denial")?
            .0,
        StatusCode::FORBIDDEN
    );
    remove_default_permission(&service, &owner, Permission::ViewServer).await?;
    assert!(
        super::super::directory::accounts(
            State(service.clone()),
            headers(&member)?,
            Query(MembershipPage::default())
        )
        .await
        .is_err()
    );
    assert_eq!(
        members(
            State(service.clone()),
            headers(&member)?,
            Query(MembershipPage::default())
        )
        .await
        .err()
        .context("contact denial")?
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        packages(
            State(service.clone()),
            headers(&member)?,
            Path(owner.membership.value.account_id.clone())
        )
        .await
        .err()
        .context("package disclosure denial")?
        .0,
        StatusCode::FORBIDDEN
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM key_packages")
        .fetch_one(service.0.store.pool())
        .await?;
    assert_eq!(count, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and real TLS WebSocket"]
async fn live_tls_notifications_recheck_channel_policy() -> Result<()> {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_rustls::{TlsConnector, rustls};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest as _};

    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact).await?;
    let mut routes = Vec::new();
    for (name, confidentiality_mode) in [
        ("public access removed", ConfidentialityMode::Public),
        ("access retained", ConfidentialityMode::Public),
        ("encrypted access removed", ConfidentialityMode::Encrypted),
    ] {
        let route = create_channel(
            State(service.clone()),
            headers(&owner)?,
            Json(ChannelCreate {
                confidentiality_mode,
                name: name.into(),
                idempotency_key: id(),
            }),
        )
        .await?
        .0;
        if confidentiality_mode == ConfidentialityMode::Encrypted {
            // Model a current leaf for the subscription authorization test.
            sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
                .bind(&route)
                .bind(&member.membership.value.device_id)
                .execute(service.0.store.pool())
                .await?;
        }
        routes.push(route);
    }
    activate_candidate(&service).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(certificate.cert.der().clone())?;
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let config = Arc::new(config);
    let connect = || async {
        let stream = tokio::net::TcpStream::connect(
            tls.origin.strip_prefix("https://").context("TLS origin")?,
        )
        .await?;
        let stream = TlsConnector::from(config.clone())
            .connect(
                rustls::pki_types::ServerName::try_from("localhost")?,
                stream,
            )
            .await?;
        let mut request = format!(
            "{}/api/v1/events",
            tls.origin.replacen("https://", "wss://", 1)
        )
        .into_client_request()?;
        request
            .headers_mut()
            .insert("authorization", format!("Bearer {}", member.token).parse()?);
        request
            .headers_mut()
            .insert("sec-websocket-protocol", WS_PROTOCOL.parse()?);
        Ok::<_, anyhow::Error>(tokio_tungstenite::client_async(request, stream).await?.0)
    };
    let mut socket = connect().await?;
    async fn next_notice(
        socket: &mut tokio_tungstenite::WebSocketStream<
            tokio_rustls::client::TlsStream<tokio::net::TcpStream>,
        >,
    ) -> Result<tokio_tungstenite::tungstenite::Bytes> {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match socket.next().await {
                    Some(Ok(Message::Binary(bytes))) => return Ok::<_, anyhow::Error>(bytes),
                    Some(Ok(Message::Ping(_))) => socket.flush().await?,
                    other => anyhow::bail!("expected authenticated notice, got {other:?}"),
                }
            }
        })
        .await?
    }
    // The second allowed route is an ordering barrier: a denied route must not
    // emit a notice, while the same established connection remains useful.
    for (expected_route, sequence) in [(&routes[0], 1), (&routes[2], 2), (&routes[1], 5)] {
        if sequence == 5 {
            for route in [&routes[0], &routes[2]] {
                let editor = channel_overrides_for_test(&service, &owner, route).await?;
                let deny = request(
                    editor.revision.try_into()?,
                    RoleChange::SetChannelOverride {
                        channel_id: route.clone(),
                        role_id: cords_protocol::roles::DEFAULT_ROLE.into(),
                        rule: cords_protocol::roles::Override {
                            allow: [].into(),
                            deny: [Permission::ReadMessages].into(),
                        },
                    },
                );
                change(&service, &owner, deny.clone()).await?;
                assert_eq!(
                    next_notice(&mut socket).await?.as_ref(),
                    notification("", 0)?.as_slice()
                );
                // Repeating the exact request must not broadcast again.
                change(&service, &owner, deny).await?;
            }
            service.0.notifications.send(Notice::DeviceAccessChanged(
                owner.membership.value.device_id.clone(),
            ))?;
            service.0.notifications.send(Notice::DeviceAccessChanged(
                member.membership.value.device_id.clone(),
            ))?;
            assert_eq!(
                next_notice(&mut socket).await?.as_ref(),
                notification("", 0)?.as_slice()
            );
            service
                .0
                .notifications
                .send(Notice::Route(routes[0].clone(), 3))?;
            service
                .0
                .notifications
                .send(Notice::Route(routes[2].clone(), 4))?;
        }
        service
            .0
            .notifications
            .send(Notice::Route(expected_route.clone(), sequence))?;
        let received = next_notice(&mut socket).await?;
        assert_eq!(
            received.as_ref(),
            notification(expected_route, sequence)?.as_slice()
        );
    }
    socket.close(None).await?;
    let mut reconnected = connect().await?;
    for (route, sequence) in [(&routes[0], 6), (&routes[2], 7), (&routes[1], 8)] {
        service
            .0
            .notifications
            .send(Notice::Route(route.clone(), sequence))?;
    }
    assert_eq!(
        next_notice(&mut reconnected).await?.as_ref(),
        notification(&routes[1], 8)?.as_slice(),
        "a new connection must filter both revoked routes"
    );
    reconnected.close(None).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn discovery_channel_snapshots_and_welcomes_observe_current_policy() -> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact).await?;
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            confidentiality_mode: ConfidentialityMode::Encrypted,
            name: "policy discovery".into(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
        .bind(&route)
        .bind(&member_id.authorization.value.device_id)
        .execute(service.0.store.pool())
        .await?;
    sqlx::query("INSERT INTO welcomes(channel_id,device_id,sequence,welcome) VALUES($1,$2,0,'opaque welcome')")
        .bind(&route).bind(&member_id.authorization.value.device_id)
        .execute(service.0.store.pool()).await?;
    let mut tx = service.0.store.pool().begin().await?;
    lifecycle::snapshot_epoch(&mut tx, &route).await?;
    tx.commit().await?;
    activate_candidate(&service).await?;

    assert_eq!(
        channels(State(service.clone()), headers(&member)?)
            .await?
            .0
            .len(),
        1
    );
    assert!(
        welcome(
            State(service.clone()),
            headers(&member)?,
            Path(route.clone())
        )
        .await
        .is_ok()
    );
    deny_channel(&service, &route, Permission::ReadMessages).await?;
    let discovered = channels(State(service.clone()), headers(&member)?).await?.0;
    assert!(
        discovered.is_empty(),
        "read-denied channels must be absent from navigation"
    );
    for epoch in [None, Some(0)] {
        let denied = channel(
            State(service.clone()),
            headers(&member)?,
            Path(route.clone()),
            Query(ChannelQuery { epoch }),
        )
        .await;
        assert_eq!(
            denied
                .err()
                .context("read-denied channel state disclosed")?
                .0,
            StatusCode::FORBIDDEN
        );
    }
    let denied = welcome(
        State(service.clone()),
        headers(&member)?,
        Path(route.clone()),
    )
    .await;
    assert_eq!(
        denied.err().context("read-denied Welcome disclosed")?.0,
        StatusCode::FORBIDDEN
    );
    deny_channel(&service, &route, Permission::ViewChannel).await?;
    assert!(
        channels(State(service.clone()), headers(&member)?)
            .await?
            .0
            .is_empty()
    );
    assert_eq!(
        channels(State(service.clone()), headers(&owner)?)
            .await?
            .0
            .len(),
        1,
        "independent owner management remains visible"
    );
    Ok(())
}

async fn activate_candidate(service: &Service) -> Result<()> {
    let mut tx = service.0.store.pool().begin().await?;
    sqlx::raw_sql(include_str!(
        "../../../../../migrations/postgres/202610210005_enforced_rbac.sql"
    ))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    crate::authorization::migration::prepare(
        &service.0.store,
        &service.0.identity.server_id(),
        &encode(service.0.identity.signing_key.verifying_key().to_bytes()),
        now()?,
    )
    .await?;
    sqlx::query("UPDATE role_policy SET active=TRUE WHERE singleton=TRUE")
        .execute(service.0.store.pool())
        .await?;
    Ok(())
}

fn request(revision: i64, change: RoleChange) -> RoleChangeRequest {
    RoleChangeRequest {
        expected_revision: revision,
        request_id: id(),
        change,
    }
}

async fn change(service: &Service, session: &Session, request: RoleChangeRequest) -> Result<u64> {
    let receipt = roles::change(State(service.clone()), headers(session)?, Json(request))
        .await?
        .0;
    receipt.verify(&encode(
        service.0.identity.signing_key.verifying_key().to_bytes(),
    ))?;
    Ok(receipt.value.revision)
}

async fn establish_delegation(
    service: &Service,
    owner: &Session,
    delegate_id: &Identity,
) -> Result<(Role, Role)> {
    let delegator = Role {
        id: id(),
        name: "assigner".into(),
        color: "#123456".into(),
        description: String::new(),
        priority: 150,
        permissions: [Permission::AssignRoles, Permission::ViewAudit].into(),
        mentionable: false,
    };
    let member_role = Role {
        id: id(),
        name: "member marker".into(),
        color: "#123456".into(),
        description: String::new(),
        priority: 10,
        permissions: std::collections::BTreeSet::new(),
        mentionable: false,
    };
    change(
        service,
        owner,
        request(
            0,
            RoleChange::PutRole {
                role: delegator.clone(),
            },
        ),
    )
    .await?;
    change(
        service,
        owner,
        request(
            1,
            RoleChange::PutRole {
                role: member_role.clone(),
            },
        ),
    )
    .await?;
    change(
        service,
        owner,
        request(
            2,
            RoleChange::AssignRole {
                account_id: delegate_id.authorization.value.account_id.clone(),
                role_id: delegator.id.clone(),
            },
        ),
    )
    .await?;
    Ok((delegator, member_role))
}

async fn assert_assignment_does_not_authorize_definition(
    service: &Service,
    delegate: &Session,
    role: &Role,
) -> Result<()> {
    // The session predates delegation; no broad credential capability grants it.
    assert!(
        !delegate
            .membership
            .value
            .capabilities
            .contains(&"server.manage".into())
    );
    let result = change(
        service,
        delegate,
        request(4, RoleChange::PutRole { role: role.clone() }),
    )
    .await;
    assert!(
        result.is_err(),
        "assignment authority cannot edit definitions"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn role_api_uses_current_delegation_and_rejects_stale_credentials_and_escalation()
-> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner_session = join(&service, &owner_id, owner_contact).await?;
    let owner = grant_fixture_owner(&service, owner_session).await?;
    let (delegate_id, delegate_contact) = identity()?;
    let delegate = join(&service, &delegate_id, delegate_contact).await?;
    let (target_id, target_contact) = identity()?;
    let _target = join(&service, &target_id, target_contact).await?;
    activate_candidate(&service).await?;
    let (delegator, member_role) = establish_delegation(&service, &owner, &delegate_id).await?;
    let assigned = request(
        3,
        RoleChange::AssignRole {
            account_id: target_id.authorization.value.account_id.clone(),
            role_id: member_role.id.clone(),
        },
    );
    assert_eq!(change(&service, &delegate, assigned.clone()).await?, 4);
    assert_eq!(change(&service, &delegate, assigned.clone()).await?, 4);
    assert_assignment_does_not_authorize_definition(&service, &delegate, &member_role).await?;
    for account in [
        &delegate_id.authorization.value.account_id,
        &owner_id.authorization.value.account_id,
    ] {
        assert!(
            change(
                &service,
                &delegate,
                request(
                    4,
                    RoleChange::AssignRole {
                        account_id: account.clone(),
                        role_id: member_role.id.clone(),
                    }
                )
            )
            .await
            .is_err()
        );
    }
    assert!(
        change(
            &service,
            &delegate,
            request(
                4,
                RoleChange::AssignRole {
                    account_id: target_id.authorization.value.account_id.clone(),
                    role_id: cords_protocol::roles::ADMIN_ROLE.into(),
                }
            )
        )
        .await
        .is_err()
    );
    let catalog = roles::catalog(State(service.clone()), headers(&delegate)?)
        .await?
        .0;
    assert!(catalog.value.active);
    change(
        &service,
        &owner,
        request(
            4,
            RoleChange::RevokeRole {
                account_id: delegate_id.authorization.value.account_id.clone(),
                role_id: delegator.id,
            },
        ),
    )
    .await?;
    // Revoking delegation removes management, while ordinary members retain
    // the read-only catalog needed to display profile role badges.
    assert!(
        roles::catalog(State(service.clone()), headers(&delegate)?)
            .await?
            .0
            .value
            .active
    );
    let hints = roles::actions(
        State(service.clone()),
        headers(&delegate)?,
        Query(roles::ActionScope::default()),
    )
    .await?
    .0
    .value;
    assert!(!hints.permissions.contains(&Permission::ManageRoles));
    assert!(!hints.permissions.contains(&Permission::AssignRoles));
    assert!(
        change(
            &service,
            &delegate,
            request(
                5,
                RoleChange::RevokeRole {
                    account_id: target_id.authorization.value.account_id.clone(),
                    role_id: member_role.id,
                }
            )
        )
        .await
        .is_err()
    );
    // A receipt remains available without reapplying its historical authority.
    assert_eq!(change(&service, &delegate, assigned).await?, 4);
    let audit: i64 = sqlx::query_scalar("SELECT count(*) FROM role_policy_changes")
        .fetch_one(service.0.store.pool())
        .await?;
    assert_eq!(audit, 5);
    Ok(())
}

async fn sibling_session(
    service: &Service,
    contact: &Contact,
    key: &ed25519_dalek::SigningKey,
) -> Result<Session> {
    let proof = join_challenge(
        State(service.clone()),
        Json(ChallengeRequest {
            contact: contact.clone(),
            purpose: "join".into(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    Ok(session(
        State(service.clone()),
        Json(SessionRequest {
            role_policy_version: Some(1),
            admission_profile: None,
            proof: cords_identity::sign(key, proof)?,
            idempotency_key: id(),
        }),
    )
    .await?
    .0)
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn enforced_fresh_owner_public_and_moderated_device_admission_are_independent() -> Result<()>
{
    let (service, _directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    let (owner_id, owner_contact) = identity()?;
    let owner = claim_ownership(
        State(service.clone()),
        Json(ownership_request(&service, &owner_id, owner_contact, &code).await?),
    )
    .await?
    .0;
    service
        .authenticate(&headers(&owner)?, "server.manage")
        .await?;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact.clone()).await?;
    service
        .authenticate(&headers(&member)?, "channel.read")
        .await?;
    let approved: bool =
        sqlx::query_scalar("SELECT approved FROM server_device_admission WHERE device_id=$1")
            .bind(&member.membership.value.device_id)
            .fetch_one(service.0.store.pool())
            .await?;
    assert!(
        !approved,
        "public account admission must not imply administrator device approval"
    );
    let moderated = Service::with_policy(
        service.0.store.clone(),
        service.0.identity.clone(),
        60,
        900,
        JoinPolicy::ModeratorApproval,
    )?;
    let key = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
    let mut authorization = member_id.authorization.value.clone();
    authorization.device_id = id();
    authorization.device_public_key = encode(key.verifying_key().to_bytes());
    authorization.generation += 1;
    authorization.previous_record_hash = Some(hash(canonical(&member_id.authorization)?));
    let authorization = member_id.sign_root(authorization)?;
    let crypto = ConversationCrypto::new(authorization.value.device_id.clone())?;
    let sibling = Contact {
        mls_binding: cords_identity::sign(
            &key,
            cords_protocol::messaging::MlsBinding {
                version: 1,
                account_id: authorization.value.account_id.clone(),
                device_id: authorization.value.device_id.clone(),
                authorization_hash: hash(canonical(&authorization)?),
                mls_public_key: encode(crypto.public_key()),
            },
        )?,
        authorization,
        user_card: None,
    };
    // Root certification admits a sibling only in account-authorized mode;
    // it never admits an unknown account to a moderated server.
    let sibling_member = sibling_session(&moderated, &sibling, &key).await?;
    moderated
        .authenticate(&headers(&sibling_member)?, "channel.read")
        .await?;
    let (stranger_id, stranger_contact) = identity()?;
    assert!(
        join(&moderated, &stranger_id, stranger_contact)
            .await
            .is_err()
    );
    sqlx::query(
        "UPDATE role_policy SET device_admission='administrator_approval' WHERE singleton=TRUE",
    )
    .execute(service.0.store.pool())
    .await?;
    assert!(
        moderated
            .authenticate(&headers(&sibling_member)?, "channel.read")
            .await
            .is_err()
    );
    assert!(sibling_session(&moderated, &sibling, &key).await.is_err());
    let approved = approve_membership(
        State(moderated.clone()),
        headers(&owner)?,
        Path(sibling.authorization.value.device_id.clone()),
    )
    .await?
    .0;
    assert_eq!(
        approved.value.account_id,
        member.membership.value.account_id
    );
    let renewed = sibling_session(&moderated, &sibling, &key).await?;
    moderated
        .authenticate(&headers(&renewed)?, "channel.read")
        .await?;
    // Public admission cannot bypass administrator device approval either.
    let (public_id, public_contact) = identity()?;
    assert!(
        join(&service, &public_id, public_contact.clone())
            .await
            .is_err()
    );
    let _approved = approve_membership(
        State(service.clone()),
        headers(&owner)?,
        Path(public_id.authorization.value.device_id.clone()),
    )
    .await?
    .0;
    let public = join(&service, &public_id, public_contact).await?;
    service
        .authenticate(&headers(&public)?, "channel.read")
        .await?;
    let accepted: bool =
        sqlx::query_scalar("SELECT accepted FROM server_account_admission WHERE account_id=$1")
            .bind(&public.membership.value.account_id)
            .fetch_one(service.0.store.pool())
            .await?;
    assert!(accepted);
    Ok(())
}

fn recovery_request(
    identity: &Identity,
    session: &Session,
    candidate: &cords_protocol::roles::ChannelRecoveryCandidate,
) -> Result<ChannelReplace> {
    let crypto = ConversationCrypto::new(session.membership.value.device_id.clone())?;
    let record = identity.sign_device(cords_protocol::messaging::ChannelSuccession {
        version: 1,
        server_id: candidate.server_id.clone(),
        predecessor: candidate.predecessor.clone(),
        successor_channel_id: id(),
        name: "explicit fresh encrypted group".into(),
        confidentiality_mode: ConfidentialityMode::Encrypted,
        initiator: identity.contact(&crypto.public_key())?,
        membership: session.membership.clone(),
        issued_at: now()?,
        nonce: id(),
    })?;
    Ok(ChannelReplace {
        recovery: Some(
            identity.sign_device(cords_protocol::roles::ChannelRemovalRecovery {
                version: 1,
                server_id: candidate.server_id.clone(),
                account_id: session.membership.value.account_id.clone(),
                device_id: session.membership.value.device_id.clone(),
                channel_id: candidate.predecessor.value.channel_id.clone(),
                policy_revision: candidate.policy_revision,
                channel_epoch: candidate.channel_epoch,
                pending_digest: candidate.pending_digest.clone(),
                succession_digest: hash(canonical(&record)?),
            })?,
        ),
        record,
        idempotency_key: id(),
    })
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn removal_recovery_is_scoped_current_owner_only_and_keeps_ordinary_guard() -> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact).await?;
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            name: "fenced predecessor".into(),
            confidentiality_mode: ConfidentialityMode::Encrypted,
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
        .bind(&route)
        .bind(&member.membership.value.device_id)
        .execute(service.0.store.pool())
        .await?;
    activate_candidate(&service).await?;
    remove_default_permission(&service, &owner, Permission::ReadMessages).await?;
    let candidates = recovery::list(
        State(service.clone()),
        headers(&owner)?,
        Query(recovery::RecoveryQuery::default()),
    )
    .await?
    .0;
    assert_eq!(candidates.len(), 1);
    assert!(candidates[0].value.committer_available);
    let attempted = recovery_request(&owner_id, &owner, &candidates[0].value)?;
    assert!(
        replace_channel(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(attempted)
        )
        .await
        .is_err()
    );
    assert!(
        recovery::list(
            State(service.clone()),
            headers(&member)?,
            Query(recovery::RecoveryQuery::default())
        )
        .await
        .is_err()
    );
    // The current owner remains a valid account/device but no longer has a leaf.
    let mut tx = service.0.store.pool().begin().await?;
    lifecycle::apply_remove(&mut tx, &route, &owner.membership.value.device_id).await?;
    let operation = lifecycle::reserve_removal(
        &mut tx,
        &route,
        &owner.membership.value.device_id,
        &member.membership.value.device_id,
        0,
    )
    .await?;
    tx.commit().await?;
    let candidates = recovery::list(
        State(service.clone()),
        headers(&owner)?,
        Query(recovery::RecoveryQuery::default()),
    )
    .await?
    .0;
    assert!(!candidates[0].value.committer_available);
    let request = recovery_request(&owner_id, &owner, &candidates[0].value)?;
    let mut ordinary = request.clone();
    ordinary.recovery = None;
    assert!(
        replace_channel(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(ordinary)
        )
        .await
        .is_err()
    );
    let mut substituted = request.clone();
    substituted.record.value.successor_channel_id = id();
    substituted.record = owner_id.sign_device(substituted.record.value)?;
    assert!(
        replace_channel(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(substituted)
        )
        .await
        .is_err()
    );
    let mut stale = request.clone();
    stale
        .recovery
        .as_mut()
        .context("proof")?
        .value
        .policy_revision += 1;
    stale.recovery = Some(owner_id.sign_device(stale.recovery.context("proof")?.value)?);
    assert!(
        replace_channel(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(stale)
        )
        .await
        .is_err()
    );
    let successor = replace_channel(
        State(service.clone()),
        headers(&owner)?,
        Path(route.clone()),
        Json(request.clone()),
    )
    .await?
    .0;
    assert_ne!(successor, route);
    assert_eq!(
        replace_channel(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(request)
        )
        .await?
        .0,
        successor
    );
    let cancelled: (bool, bool) =
        sqlx::query_as("SELECT complete,cancelled FROM roster_operations WHERE id=$1")
            .bind(&operation.operation_id)
            .fetch_one(service.0.store.pool())
            .await?;
    assert_eq!(cancelled, (false, true));
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM channel_recovery_audit WHERE predecessor_id=$1 AND successor_id=$2",
    )
    .bind(&route)
    .bind(&successor)
    .fetch_one(service.0.store.pool())
    .await?;
    assert_eq!(audits, 1);
    assert!(
        recovery::list(
            State(service.clone()),
            headers(&owner)?,
            Query(recovery::RecoveryQuery::default())
        )
        .await?
        .0
        .is_empty()
    );
    let view = channel(
        State(service.clone()),
        headers(&owner)?,
        Path(successor),
        Query(ChannelQuery { epoch: None }),
    )
    .await?
    .0;
    assert_eq!(view.epoch, 0);
    assert_eq!(view.members.len(), 1);
    assert!(view.binding.is_none());
    assert!(
        channel(
            State(service.clone()),
            headers(&owner)?,
            Path(route),
            Query(ChannelQuery { epoch: None })
        )
        .await
        .is_err()
    );
    Ok(())
}

fn application(session: &Session, route: &str) -> Result<EventUpload> {
    // Relay authorization test only. The server neither decrypts this fixture nor
    // treats it as proof of cryptographic continuity (tested separately).
    let crypto = ConversationCrypto::new(session.membership.value.device_id.clone())?;
    crypto.create(route)?;
    Ok(EventUpload {
        protocol_version: 1,
        event_id: id(),
        route_kind: "channel".into(),
        route_id: route.into(),
        sender_member_id: session.membership.value.member_id.clone(),
        sender_device_id: session.membership.value.device_id.clone(),
        client_created_at: now()?,
        content_encoding: "mls.application".into(),
        ciphertext: encode(crypto.encrypt(route, b"authorization fixture")?),
        attachment_references: Vec::new(),
        public_message: None,
        idempotency_key: id(),
    })
}

async fn deny_channel(service: &Service, route: &str, permission: Permission) -> Result<()> {
    use cords_protocol::roles::{DEFAULT_ROLE, Override, Overrides};
    let overrides: Overrides = [(
        DEFAULT_ROLE.into(),
        Override {
            allow: std::collections::BTreeSet::new(),
            deny: [permission].into(),
        },
    )]
    .into();
    sqlx::query("UPDATE channel_access_policy SET overrides=$1 WHERE channel_id=$2")
        .bind(json(&overrides)?)
        .bind(route)
        .execute(service.0.store.pool())
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and real TLS"]
async fn known_route_http_denies_old_session_in_both_channel_modes() -> Result<()> {
    use cords_protocol::messaging::{Message, PublicMessage};
    let (service, _directory) = fixture().await?;
    let (owner_id, contact) = identity()?;
    let owner = grant_fixture_owner(&service, join(&service, &owner_id, contact).await?).await?;
    let (member_id, contact) = identity()?;
    let member = join(&service, &member_id, contact.clone()).await?;
    let mut routes = Vec::new();
    for confidentiality_mode in [ConfidentialityMode::Public, ConfidentialityMode::Encrypted] {
        let route = create_channel(
            State(service.clone()),
            headers(&owner)?,
            Json(ChannelCreate {
                name: "direct HTTP policy".into(),
                confidentiality_mode,
                idempotency_key: id(),
            }),
        )
        .await?
        .0;
        if confidentiality_mode == ConfidentialityMode::Encrypted {
            sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
                .bind(&route)
                .bind(&member.membership.value.device_id)
                .execute(service.0.store.pool())
                .await?;
        }
        routes.push((route, confidentiality_mode));
    }
    activate_candidate(&service).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let http = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_der(certificate.cert.der())?)
        .timeout(Duration::from_secs(10))
        .build()?;
    for (route, mode) in routes {
        let events = format!("{}/api/v1/routes/{route}/events", tls.origin);
        let read = || http.get(&events).bearer_auth(&member.token);
        let change_permission = |permission: Option<Permission>| {
            let service = &service;
            let owner = &owner;
            let route = &route;
            async move {
                let editor = channel_overrides_for_test(service, owner, route).await?;
                change(
                    service,
                    owner,
                    request(
                        editor.revision.try_into()?,
                        RoleChange::SetChannelOverride {
                            channel_id: route.clone(),
                            role_id: cords_protocol::roles::DEFAULT_ROLE.into(),
                            rule: cords_protocol::roles::Override {
                                allow: [].into(),
                                deny: permission.into_iter().collect(),
                            },
                        },
                    ),
                )
                .await?;
                Ok::<_, anyhow::Error>(())
            }
        };
        assert_eq!(read().send().await?.status(), StatusCode::OK);
        let mut upload = application(&member, &route)?;
        if mode == ConfidentialityMode::Public {
            upload.content_encoding = "public.signed".into();
            upload.ciphertext.clear();
            upload.public_message = Some(Box::new(member_id.sign_device(PublicMessage {
                version: 1,
                server_id: service.0.identity.server_id(),
                channel_id: route.clone(),
                event_id: upload.event_id.clone(),
                idempotency_key: upload.idempotency_key.clone(),
                contact: contact.clone(),
                membership: member.membership.clone(),
                message: Message {
                    schema_version: 1,
                    message_id: id(),
                    sender_account_id: member.membership.value.account_id.clone(),
                    sender_device_id: upload.sender_device_id.clone(),
                    client_timestamp: upload.client_created_at,
                    attachments: Vec::new(),
                    event_kind: "message.create".into(),
                    body: "signed authorization control".into(),
                },
            })?));
        }
        change_permission(Some(Permission::SendMessages)).await?;
        assert_eq!(
            http.post(&events)
                .bearer_auth(&member.token)
                .json(&upload)
                .send()
                .await?
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(read().send().await?.status(), StatusCode::OK);
        change_permission(Some(Permission::ReadMessages)).await?;
        assert_eq!(read().send().await?.status(), StatusCode::FORBIDDEN);
        let fresh_challenge = challenge(
            &service,
            ChallengeRequest {
                contact: contact.clone(),
                purpose: "authenticate".into(),
                idempotency_key: id(),
            },
        )
        .await?;
        let fresh = session(
            State(service.clone()),
            Json(SessionRequest {
                role_policy_version: Some(1),
                admission_profile: None,
                proof: member_id.sign_device(fresh_challenge)?,
                idempotency_key: id(),
            }),
        )
        .await?
        .0;
        assert_ne!(fresh.token, member.token);
        assert_eq!(
            http.get(&events)
                .bearer_auth(&fresh.token)
                .send()
                .await?
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            http.post(&events)
                .bearer_auth(&fresh.token)
                .json(&upload)
                .send()
                .await?
                .status(),
            StatusCode::FORBIDDEN
        );
        if mode == ConfidentialityMode::Encrypted {
            assert_eq!(
                http.get(format!("{}/api/v1/channels/{route}/welcome", tls.origin))
                    .bearer_auth(&member.token)
                    .send()
                    .await?
                    .status(),
                StatusCode::FORBIDDEN
            );
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM route_events WHERE route_id=$1")
            .bind(&route)
            .fetch_one(service.0.store.pool())
            .await?;
        assert_eq!(count, 0);
        if mode == ConfidentialityMode::Public {
            change_permission(None).await?;
            assert_eq!(
                http.get(&events)
                    .bearer_auth(&fresh.token)
                    .send()
                    .await?
                    .status(),
                StatusCode::OK
            );
        }
    }
    Ok(())
}

async fn channel_overrides_for_test(
    service: &Service,
    actor: &Session,
    route: &str,
) -> Result<cords_protocol::roles::ChannelOverrides> {
    Ok(
        roles::channel_overrides(State(service.clone()), headers(actor)?, Path(route.into()))
            .await?
            .0
            .value,
    )
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn application_and_history_reauthorize_current_channel_policy_and_exclusions() -> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact).await?;
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            confidentiality_mode: ConfidentialityMode::Encrypted,
            name: "restricted".into(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
        .bind(&route)
        .bind(&member_id.authorization.value.device_id)
        .execute(service.0.store.pool())
        .await?;
    activate_candidate(&service).await?;
    let accepted = upload_event(
        State(service.clone()),
        headers(&member)?,
        Path(route.clone()),
        Json(application(&member, &route)?),
    )
    .await?
    .0;
    assert_eq!(accepted.server_sequence, 1);
    deny_channel(&service, &route, Permission::SendMessages).await?;
    let denied = upload_event(
        State(service.clone()),
        headers(&member)?,
        Path(route.clone()),
        Json(application(&member, &route)?),
    )
    .await;
    let status = denied.err().context("current send denial bypassed")?.0;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let history = super::history(
        State(service.clone()),
        headers(&member)?,
        Path(route.clone()),
        Query(HistoryQuery { after: 0 }),
    )
    .await?
    .0;
    assert_eq!(history.len(), 1);
    // A mixed-version deployment can serve ordinary history until the
    // first explicit activation. Existing tokens do not bypass the floor.
    assert!(!service.0.store.require_action_readers(false).await?);
    assert!(service.0.store.require_action_readers(true).await?);
    let reopened = cords_storage::PostgresStore::from_pool(service.0.store.pool().clone());
    reopened.require_current().await?;
    assert!(reopened.require_action_readers(false).await?);
    let discovery = service.0.identity.signed_metadata_with_reader_policy(
        "Retained", "public", true, false, true,
    )?;
    discovery.metadata.verify(&discovery.signature)?;
    let features = &discovery.metadata.features;
    assert!(features.iter().any(|f| f == cords_protocol::interactions::REQUIRED_READER));
    assert!(!features.iter().any(|f| f == cords_protocol::interactions::FEATURE));
    let read_page = |request| super::history(
        State(service.clone()), request, Path(route.clone()), Query(HistoryQuery { after: 0 }),
    );
    for declaration in [None, Some("message-actions-v0")] {
        let mut legacy = headers(&member)?;
        if let Some(value) = declaration {
            legacy.insert(cords_protocol::interactions::READER_HEADER, value.parse()?);
        }
        let error = read_page(legacy).await.err().context("legacy history escaped")?;
        assert_eq!(error.1, "CORDS_HISTORY_READER_UPGRADE_REQUIRED");
    }
    let mut current = headers(&member)?;
    current.insert(cords_protocol::interactions::READER_HEADER, cords_protocol::interactions::FEATURE.parse()?);
    assert_eq!(read_page(current.clone()).await?.0.len(), 1);
    current.append(cords_protocol::interactions::READER_HEADER, "bogus".parse()?);
    assert!(read_page(current).await.is_err());
    deny_channel(&service, &route, Permission::ReadMessages).await?;
    let denied = super::history(
        State(service.clone()),
        headers(&member)?,
        Path(route.clone()),
        Query(HistoryQuery { after: 0 }),
    )
    .await;
    let status = denied.err().context("current read denial bypassed")?.0;
    assert_eq!(status, StatusCode::FORBIDDEN);
    sqlx::query("UPDATE channel_access_policy SET overrides='{}' WHERE channel_id=$1")
        .bind(&route)
        .execute(service.0.store.pool())
        .await?;
    sqlx::query("INSERT INTO channel_device_exclusions VALUES($1,$2)")
        .bind(&route)
        .bind(&member_id.authorization.value.device_id)
        .execute(service.0.store.pool())
        .await?;
    assert!(
        super::history(
            State(service.clone()),
            headers(&member)?,
            Path(route.clone()),
            Query(HistoryQuery { after: 0 })
        )
        .await
        .is_err()
    );
    assert!(
        upload_event(
            State(service.clone()),
            headers(&member)?,
            Path(route.clone()),
            Json(application(&member, &route)?)
        )
        .await
        .is_err()
    );
    let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM route_events WHERE route_id=$1),(SELECT count(*) FROM channel_account_access WHERE channel_id=$1 AND account_id=$2)")
        .bind(&route).bind(&member_id.authorization.value.account_id).fetch_one(service.0.store.pool()).await?;
    assert_eq!(
        counts,
        (1, 1),
        "denials append no event and account eligibility cannot override exclusion"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn delegated_server_grants_replace_legacy_capabilities_without_granting_roster_management()
-> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner_session = join(&service, &owner_id, owner_contact).await?;
    let owner = grant_fixture_owner(&service, owner_session).await?;
    let (delegate_id, delegate_contact) = identity()?;
    let delegate = join(&service, &delegate_id, delegate_contact).await?;
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            name: "guarded".into(),
            confidentiality_mode: ConfidentialityMode::Encrypted,
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
        .bind(&route)
        .bind(&delegate_id.authorization.value.device_id)
        .execute(service.0.store.pool())
        .await?;
    activate_candidate(&service).await?;
    assert!(
        !delegate
            .membership
            .value
            .capabilities
            .contains(&"server.manage".to_owned())
    );
    assert!(
        service
            .authenticate(&headers(&delegate)?, "server.manage")
            .await
            .is_err()
    );
    let role = Role {
        id: id(),
        name: "server staff".into(),
        color: "#83bdd9".into(),
        description: String::new(),
        priority: 150,
        permissions: [Permission::ManageServer, Permission::ApproveAccounts].into(),
        mentionable: false,
    };
    change(
        &service,
        &owner,
        request(0, RoleChange::PutRole { role: role.clone() }),
    )
    .await?;
    change(
        &service,
        &owner,
        request(
            1,
            RoleChange::AssignRole {
                account_id: delegate_id.authorization.value.account_id.clone(),
                role_id: role.id.clone(),
            },
        ),
    )
    .await?;
    service
        .authenticate(&headers(&delegate)?, "server.manage")
        .await?;
    assert!(
        membership_requests(
            State(service.clone()),
            headers(&delegate)?,
            Query(MembershipPage {
                after: String::new(),
                profiles: false
            })
        )
        .await?
        .0
        .is_empty()
    );
    // Default MLS participation is not authority to add arbitrary participants.
    let result = roster(
        State(service.clone()),
        headers(&delegate)?,
        Path(route.clone()),
        Json(RosterRequest {
            action: RosterAction::Add,
            target_device_id: owner_id.authorization.value.device_id.clone(),
            idempotency_key: id(),
        }),
    )
    .await;
    assert_eq!(
        result
            .err()
            .context("roster management unexpectedly allowed")?
            .0,
        StatusCode::FORBIDDEN
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM roster_operations WHERE channel_id=$1")
            .bind(&route)
            .fetch_one(service.0.store.pool())
            .await?;
    assert_eq!(count, 0);
    change(
        &service,
        &owner,
        request(
            2,
            RoleChange::RevokeRole {
                account_id: delegate_id.authorization.value.account_id.clone(),
                role_id: role.id,
            },
        ),
    )
    .await?;
    assert!(
        service
            .authenticate(&headers(&delegate)?, "server.manage")
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn role_changes_queue_signed_removal_and_fence_only_affected_channel() -> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact).await?;
    let mut routes = Vec::new();
    for name in ["affected", "unaffected"] {
        let route = create_channel(
            State(service.clone()),
            headers(&owner)?,
            Json(ChannelCreate {
                name: name.into(),
                confidentiality_mode: ConfidentialityMode::Encrypted,
                idempotency_key: id(),
            }),
        )
        .await?
        .0;
        sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
            .bind(&route)
            .bind(&member_id.authorization.value.device_id)
            .execute(service.0.store.pool())
            .await?;
        routes.push(route);
    }
    activate_candidate(&service).await?;
    let mut marker = Role {
        id: id(),
        name: "restricted marker".into(),
        color: "#83bdd9".into(),
        description: String::new(),
        priority: 10,
        permissions: [].into(),
        mentionable: false,
    };
    change(
        &service,
        &owner,
        request(
            0,
            RoleChange::PutRole {
                role: marker.clone(),
            },
        ),
    )
    .await?;
    change(
        &service,
        &owner,
        request(
            1,
            RoleChange::AssignRole {
                account_id: member_id.authorization.value.account_id.clone(),
                role_id: marker.id.clone(),
            },
        ),
    )
    .await?;
    let overrides: cords_protocol::roles::Overrides = [(
        marker.id.clone(),
        cords_protocol::roles::Override {
            allow: [].into(),
            deny: [Permission::ReadMessages].into(),
        },
    )]
    .into();
    sqlx::query("UPDATE channel_access_policy SET overrides=$1 WHERE channel_id=$2")
        .bind(json(&overrides)?)
        .bind(&routes[0])
        .execute(service.0.store.pool())
        .await?;
    marker.name = "renamed marker".into();
    let mutation = request(2, RoleChange::PutRole { role: marker });
    assert_eq!(change(&service, &owner, mutation.clone()).await?, 3);
    assert_eq!(change(&service, &owner, mutation).await?, 3);
    let pending = lifecycle::pending_removals(
        State(service.clone()),
        headers(&owner)?,
        Path(routes[0].clone()),
    )
    .await?
    .0;
    assert_eq!(pending.len(), 1);
    let cords_protocol::messaging::PolicyRemoval::ServerPolicy { device_id, policy } = &pending[0]
    else {
        anyhow::bail!("missing signed server policy evidence");
    };
    policy.verify(&encode(
        service.0.identity.signing_key.verifying_key().as_bytes(),
    ))?;
    assert_eq!(device_id, &member_id.authorization.value.device_id);
    assert_eq!(
        policy.value.account_id,
        member_id.authorization.value.account_id
    );
    assert_eq!(policy.value.channel_id, routes[0]);
    assert_eq!(policy.value.policy_revision, 3);
    assert_eq!(policy.value.channel_epoch, 0);
    assert!(
        history(
            State(service.clone()),
            headers(&member)?,
            Path(routes[0].clone()),
            Query(HistoryQuery { after: 0 })
        )
        .await
        .is_err()
    );
    let blocked = upload_event(
        State(service.clone()),
        headers(&owner)?,
        Path(routes[0].clone()),
        Json(application(&owner, &routes[0])?),
    )
    .await;
    let error = blocked
        .err()
        .context("protected channel send was not fenced")?;
    assert_eq!(error.0, StatusCode::CONFLICT);
    assert_eq!(error.1, "CORDS_CHANNEL_REMOVAL_PENDING");
    assert!(
        history(
            State(service.clone()),
            headers(&owner)?,
            Path(routes[0].clone()),
            Query(HistoryQuery { after: 0 })
        )
        .await?
        .0
        .is_empty()
    );
    assert_eq!(
        upload_event(
            State(service.clone()),
            headers(&owner)?,
            Path(routes[1].clone()),
            Json(application(&owner, &routes[1])?)
        )
        .await?
        .0
        .server_sequence,
        1
    );
    // Restoring eligibility never silently revives the excluded old leaf.
    sqlx::query("UPDATE channel_access_policy SET overrides='{}' WHERE channel_id=$1")
        .bind(&routes[0])
        .execute(service.0.store.pool())
        .await?;
    assert!(
        history(
            State(service.clone()),
            headers(&member)?,
            Path(routes[0].clone()),
            Query(HistoryQuery { after: 0 })
        )
        .await
        .is_err()
    );
    let operation = roster(
        State(service.clone()),
        headers(&owner)?,
        Path(routes[0].clone()),
        Json(RosterRequest {
            action: RosterAction::Remove,
            target_device_id: device_id.clone(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    assert_eq!(operation.action, RosterAction::Remove);
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn discretionary_removal_evidence_survives_requester_and_allows_committer_takeover()
-> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, contact) = identity()?;
    let owner = grant_fixture_owner(&service, join(&service, &owner_id, contact).await?).await?;
    let (target_id, contact) = identity()?;
    let _target = join(&service, &target_id, contact).await?;
    let (committer_id, contact) = identity()?;
    let committer = join(&service, &committer_id, contact).await?;
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            name: "removal evidence".into(),
            confidentiality_mode: ConfidentialityMode::Encrypted,
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    for device in [
        &target_id.authorization.value.device_id,
        &committer_id.authorization.value.device_id,
    ] {
        sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
            .bind(&route)
            .bind(device)
            .execute(service.0.store.pool())
            .await?;
    }
    activate_candidate(&service).await?;
    let request = RosterRequest {
        action: RosterAction::Remove,
        target_device_id: target_id.authorization.value.device_id.clone(),
        idempotency_key: id(),
    };
    let abandoned = roster(
        State(service.clone()),
        headers(&owner)?,
        Path(route.clone()),
        Json(request),
    )
    .await?
    .0;
    let removals = lifecycle::pending_removals(
        State(service.clone()),
        headers(&committer)?,
        Path(route.clone()),
    )
    .await?
    .0;
    let [cords_protocol::messaging::PolicyRemoval::ServerPolicy { device_id, policy }] =
        removals.as_slice()
    else {
        anyhow::bail!("missing durable discretionary removal evidence");
    };
    policy.verify(&encode(
        service.0.identity.signing_key.verifying_key().to_bytes(),
    ))?;
    assert_eq!(device_id, &target_id.authorization.value.device_id);
    assert_eq!(
        policy.value.account_id,
        target_id.authorization.value.account_id
    );
    // This participant has CommitMls through $default, without ManageChannelMembers.
    let replacement = roster(
        State(service.clone()),
        headers(&committer)?,
        Path(route.clone()),
        Json(RosterRequest {
            action: RosterAction::Remove,
            target_device_id: device_id.clone(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    assert_ne!(abandoned.operation_id, replacement.operation_id);
    let rejected = commit(
        State(service.clone()),
        headers(&owner)?,
        Path(route.clone()),
        Json(CommitUpload {
            operation_id: abandoned.operation_id.clone(),
            base_epoch: abandoned.base_epoch,
            commit: encode(b"superseded commit bytes must never be appended"),
            welcome: String::new(),
            binding: owner_id.sign_device(cords_protocol::messaging::GroupBinding {
                version: 1,
                server_id: service.0.identity.server_id(),
                channel_id: route.clone(),
                creator_device_id: owner.membership.value.device_id.clone(),
                group_id: route.clone(),
            })?,
            idempotency_key: id(),
        }),
    )
    .await
    .err()
    .context("superseded removal commit must be rejected")?;
    assert_eq!(rejected.0, StatusCode::CONFLICT);
    assert_eq!(rejected.1, "CORDS_MLS_RESERVATION_LOST");
    let cancelled: bool = sqlx::query_scalar("SELECT cancelled FROM roster_operations WHERE id=$1")
        .bind(&abandoned.operation_id)
        .fetch_one(service.0.store.pool())
        .await?;
    assert!(cancelled);
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM roster_operations WHERE channel_id=$1 AND NOT complete AND NOT cancelled")
        .bind(&route).fetch_one(service.0.store.pool()).await?;
    assert_eq!(pending, 1);
    let proofs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM channel_policy_removal_proofs WHERE channel_id=$1",
    )
    .bind(&route)
    .fetch_one(service.0.store.pool())
    .await?;
    assert_eq!(proofs, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn enforced_sessions_require_explicit_negotiation_and_preserve_unused_proofs() -> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact.clone()).await?;
    sqlx::query("UPDATE sessions SET role_policy_version=NULL WHERE device_id=$1")
        .bind(&member_id.authorization.value.device_id)
        .execute(service.0.store.pool())
        .await?;
    activate_candidate(&service).await?;
    service
        .authenticate(&headers(&owner)?, "server.manage")
        .await?;
    let failure = service
        .authenticate(&headers(&member)?, "channel.read")
        .await
        .err()
        .context("legacy session was accepted")?;
    assert_eq!(failure.0, StatusCode::UPGRADE_REQUIRED);
    assert_eq!(failure.1, "CORDS_CLIENT_UPGRADE_REQUIRED");
    let challenge = auth_challenge(
        State(service.clone()),
        Json(ChallengeRequest {
            contact: member_contact,
            purpose: "authenticate".into(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    let challenge_id = challenge.challenge_id.clone();
    let mut request = SessionRequest {
        role_policy_version: None,
        proof: member_id.sign_device(challenge)?,
        idempotency_key: id(),
        admission_profile: None,
    };
    for version in [None, Some(99)] {
        request.role_policy_version = version;
        let failure = session(State(service.clone()), Json(request.clone()))
            .await
            .err()
            .context("unsupported negotiation was accepted")?;
        assert_eq!(failure.0, StatusCode::UPGRADE_REQUIRED);
        let consumed: bool = sqlx::query_scalar("SELECT consumed FROM auth_challenges WHERE id=$1")
            .bind(&challenge_id)
            .fetch_one(service.0.store.pool())
            .await?;
        assert!(!consumed);
    }
    request.role_policy_version = Some(1);
    let upgraded = session(State(service.clone()), Json(request)).await?.0;
    service
        .authenticate(&headers(&upgraded)?, "channel.read")
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn enrollment_rechecks_target_policy_at_reservation_and_commit() -> Result<()> {
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let member_id = Identity::generate(now()?)?;
    let crypto = ConversationCrypto::new(member_id.authorization.value.device_id.clone())?;
    let member = join(
        &service,
        &member_id,
        member_id.contact(&crypto.public_key())?,
    )
    .await?;
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            name: "explicit enrollment".into(),
            confidentiality_mode: ConfidentialityMode::Encrypted,
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    activate_candidate(&service).await?;
    let target = &member.membership.value.device_id;
    sqlx::query(
        "UPDATE role_policy SET device_admission='administrator_approval' WHERE singleton=TRUE",
    )
    .execute(service.0.store.pool())
    .await?;
    let published = upload_package(
        State(service.clone()),
        headers(&member)?,
        Json(KeyPackageUpload {
            key_package: encode(crypto.key_package()?),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    assert!(!published.is_empty());
    // An approved account need not already be included in the restricted channel.
    // The explicit authorized add establishes that boundary only at commit.
    sqlx::query("INSERT INTO channel_device_exclusions(channel_id,device_id) VALUES($1,$2)")
        .bind(&route)
        .bind(target)
        .execute(service.0.store.pool())
        .await?;
    let operation = roster(
        State(service.clone()),
        headers(&owner)?,
        Path(route.clone()),
        Json(RosterRequest {
            action: RosterAction::Add,
            target_device_id: target.clone(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    let upload = CommitUpload {
        operation_id: operation.operation_id,
        base_epoch: operation.base_epoch,
        commit: encode(b"opaque MLS relay test"),
        welcome: encode(b"opaque Welcome relay test"),
        binding: owner_id.sign_device(cords_protocol::messaging::GroupBinding {
            version: 1,
            server_id: service.0.identity.server_id(),
            channel_id: route.clone(),
            creator_device_id: owner.membership.value.device_id.clone(),
            group_id: route.clone(),
        })?,
        idempotency_key: id(),
    };
    sqlx::query("UPDATE server_device_admission SET approved=FALSE WHERE device_id=$1")
        .bind(target)
        .execute(service.0.store.pool())
        .await?;
    assert!(
        commit(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(upload.clone())
        )
        .await
        .is_err()
    );
    let epoch: i64 = sqlx::query_scalar("SELECT epoch FROM channels WHERE id=$1")
        .bind(&route)
        .fetch_one(service.0.store.pool())
        .await?;
    assert_eq!(epoch, 0);
    sqlx::query("UPDATE server_device_admission SET approved=TRUE WHERE device_id=$1")
        .bind(target)
        .execute(service.0.store.pool())
        .await?;
    deny_channel(&service, &route, Permission::ReadMessages).await?;
    assert!(
        commit(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(upload.clone())
        )
        .await
        .is_err()
    );
    sqlx::query("UPDATE channel_access_policy SET overrides='{}' WHERE channel_id=$1")
        .bind(&route)
        .execute(service.0.store.pool())
        .await?;
    let committed = commit(
        State(service.clone()),
        headers(&owner)?,
        Path(route.clone()),
        Json(upload),
    )
    .await?
    .0;
    assert_eq!(committed.server_sequence, 1);
    let enrolled: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channel_account_access WHERE channel_id=$1 AND account_id=$2) AND NOT EXISTS(SELECT 1 FROM channel_device_exclusions WHERE channel_id=$1 AND device_id=$3)")
        .bind(&route).bind(&member.membership.value.account_id).bind(target).fetch_one(service.0.store.pool()).await?;
    assert!(enrolled);
    let mut tx = service.0.store.pool().begin().await?;
    lifecycle::apply_remove(&mut tx, &route, target).await?;
    tx.commit().await?;
    let excluded: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channel_device_exclusions WHERE channel_id=$1 AND device_id=$2)")
        .bind(&route).bind(target).fetch_one(service.0.store.pool()).await?;
    assert!(excluded);
    sqlx::query("UPDATE server_device_admission SET approved=FALSE WHERE device_id=$1")
        .bind(target)
        .execute(service.0.store.pool())
        .await?;
    assert!(
        roster(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Json(RosterRequest {
                action: RosterAction::Add,
                target_device_id: target.clone(),
                idempotency_key: id(),
            })
        )
        .await
        .is_err()
    );
    let reserved: i64 =
        sqlx::query_scalar("SELECT count(*) FROM roster_operations WHERE channel_id=$1")
            .bind(&route)
            .fetch_one(service.0.store.pool())
            .await?;
    assert_eq!(reserved, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and independent TLS/MLS clients"]
async fn attachment_transfers_over_authenticated_tls() -> Result<()> {
    use cords_client_core::client::{ApiFailure, Client};
    use cords_protocol::attachments::{ATTACHMENT_FORMAT_V1, AttachmentUploadV1};
    use std::sync::atomic::{AtomicBool, Ordering};
    use uuid::Uuid;

    let (service, _directory, code) = fixture_with_state(false).await?;
    let root = tempfile::tempdir()?;
    let blobs = root.path().join("blobs");
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(blobs.clone())?,
    );
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let interrupt_chunk_ack = Arc::new(AtomicBool::new(false));
    let tls = https_fixture_der_with_chunk_fault(
        &service,
        certificate.cert.der().to_vec(),
        certificate.signing_key.serialize_der(),
        "127.0.0.1:0",
        Some(interrupt_chunk_ack.clone()),
    )
    .await?;
    let ca = root.path().join("test-ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let mut owner = Client::open(
        &root.path().join("owner"),
        &migrations,
        Some(b"synthetic owner attachment vault"),
        Some(&ca),
    )
    .await?;
    let mut member = Client::open(
        &root.path().join("member"),
        &migrations,
        Some(b"synthetic member attachment vault"),
        Some(&ca),
    )
    .await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    let (legacy_identity, legacy_contact) = identity()?;
    let legacy = join(&service, &legacy_identity, legacy_contact).await?;
    let legacy_http = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_der(certificate.cert.der())?)
        .build()?;
    member.trust(&tls.origin).await?;
    member.authenticate().await?;
    let encrypted = owner.create_channel("encrypted attachments").await?;
    let public = owner
        .create_channel_with_mode("public attachments", ConfidentialityMode::Public)
        .await?;
    member.publish_key_package().await?;
    owner
        .add_member(&encrypted, &member.status().device_id)
        .await?;
    member.join_channel(&encrypted).await?;
    activate_candidate(&service).await?;
    owner
        .send(&public, "ordinary text for protocol-v1 readers")
        .await?;
    let legacy_events = format!("{}/api/v1/routes/{public}/events", tls.origin);
    let text: Vec<RouteEvent> = legacy_http
        .get(&legacy_events)
        .bearer_auth(&legacy.token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let legacy_cursor = text.last().context("legacy text missing")?.server_sequence;

    for route in [&public, &encrypted] {
        let route_id = Uuid::parse_str(route)?;
        let upload = AttachmentUploadV1 {
            server_id: service.0.identity.server_id(),
            format: ATTACHMENT_FORMAT_V1,
            route_id,
            upload_id: Uuid::now_v7(),
            ciphertext_len: 17,
        };
        let pending = owner.reserve_attachment(&upload).await?;
        assert_eq!(owner.reserve_attachment(&upload).await?, pending);
        assert!(owner.seal_attachment(pending.object_id).await.is_err());
        assert!(
            member
                .submit_attachment_chunk(&pending, 0, vec![0; 17])
                .await
                .is_err()
        );
        owner
            .submit_attachment_chunk(&pending, 0, vec![0; 17])
            .await?;
        assert!(blobs.join(pending.object_id.to_string()).exists());
        owner.cancel_attachment(pending.object_id).await?;
        assert!(
            owner
                .submit_attachment_chunk(&pending, 0, vec![0; 17])
                .await
                .is_err()
        );

        let marker = b"synthetic attachment plaintext marker";
        let staged = owner
            .stage_attachment(
                route_id,
                u64::try_from(marker.len())?,
                "test.bin".into(),
                "application/octet-stream".into(),
                marker.as_slice(),
            )
            .await?;
        if route == &public {
            interrupt_chunk_ack.store(true, Ordering::Release);
            let error = owner
                .resume_attachment(staged)
                .await
                .expect_err("lost acknowledgement should interrupt the active upload");
            assert!(error.chain().any(|cause| {
                cause
                    .downcast_ref::<reqwest::Error>()
                    .is_some_and(reqwest::Error::is_timeout)
            }));
            assert!(!interrupt_chunk_ack.load(Ordering::Acquire));
            assert!(blobs.join(staged.to_string()).join("0").is_file());
        }
        let (descriptor, cleanup) = tokio::join!(
            owner.resume_attachment(staged),
            super::super::attachments::collect(&service)
        );
        cleanup?;
        let descriptor = descriptor?;
        drop(owner);
        owner = Client::open(
            &root.path().join("owner"),
            &migrations,
            Some(b"synthetic owner attachment vault"),
            Some(&ca),
        )
        .await?;
        assert_eq!(owner.staged_attachment_ids().await?, vec![staged]);
        assert_eq!(
            owner.attachment_drafts(route_id).await?,
            vec![(staged, descriptor.filename.clone())],
            "a staged draft survives reopening the vault"
        );
        let sibling = if route == &public {
            &encrypted
        } else {
            &public
        };
        assert!(owner.attachment_drafts(sibling.parse()?).await?.is_empty());
        assert_eq!(
            owner.resume_attachment(staged).await?.ciphertext_hash,
            descriptor.ciphertext_hash
        );
        let chunk = std::fs::read(blobs.join(descriptor.object_id.to_string()).join("0"))?;
        assert!(!chunk.windows(marker.len()).any(|window| window == marker));
        assert!(
            member
                .download_attachment(route_id, &descriptor, Vec::new())
                .await
                .is_err()
        );
        if route == &public {
            let other_route = &encrypted;
            let invalid = owner
                .stage_send_with_attachments(
                    other_route,
                    "cross-route association must roll back",
                    vec![descriptor.clone()],
                )
                .await?;
            assert!(owner.flush().await.is_err());
            assert_eq!(
                owner.attachment_drafts(route_id).await?,
                vec![(staged, descriptor.filename.clone())],
                "rejection in another route must leave the actual draft alone"
            );
            member.sync_route(other_route).await?;
            assert!(
                !member
                    .history(other_route)
                    .await?
                    .iter()
                    .any(|message| message.message_id == invalid)
            );
        }

        let unsealed = owner
            .reserve_attachment(&AttachmentUploadV1 {
                server_id: service.0.identity.server_id(),
                format: ATTACHMENT_FORMAT_V1,
                route_id,
                upload_id: Uuid::now_v7(),
                ciphertext_len: descriptor.ciphertext_len,
            })
            .await?;
        let mut unsealed_descriptor = descriptor.clone();
        unsealed_descriptor.object_id = unsealed.object_id;
        let invalid = owner
            .stage_send_with_attachments(
                route,
                "unsealed association must roll back",
                vec![unsealed_descriptor],
            )
            .await?;
        assert!(owner.flush().await.is_err());
        member.sync_route(route).await?;
        assert!(
            !member
                .history(route)
                .await?
                .iter()
                .any(|message| message.message_id == invalid)
        );
        owner.cancel_attachment(unsealed.object_id).await?;

        let sent = owner
            .stage_send_with_attachments(route, "file attached", vec![descriptor.clone()])
            .await?;
        assert!(
            owner.attachment_drafts(route_id).await?.is_empty(),
            "a durable outgoing record takes ownership before the network submission"
        );
        assert_eq!(owner.staged_attachment_ids().await?, vec![staged]);
        let (delivery, cleanup) =
            tokio::join!(owner.flush(), super::super::attachments::collect(&service));
        cleanup?;
        delivery?;
        owner.flush().await?;
        if route == &public {
            let response = legacy_http
                .get(&legacy_events)
                .query(&[("after", legacy_cursor)])
                .bearer_auth(&legacy.token)
                .send()
                .await?;
            assert_eq!(response.status(), StatusCode::UPGRADE_REQUIRED);
            let body: serde_json::Value = response.json().await?;
            assert_eq!(body["code"], "CORDS_ATTACHMENT_FORMAT_REQUIRED");
        }
        assert!(owner.staged_attachment_ids().await?.is_empty());
        let messages = member.sync_route(route).await?;
        let message = messages
            .messages
            .iter()
            .find(|message| message.message_id == sent)
            .context("recipient attachment message missing")?;
        let mut output = Vec::new();
        member
            .download_attachment(route_id, &message.attachments[0], &mut output)
            .await?;
        assert_eq!(output, marker);
        let chunk_path = blobs.join(descriptor.object_id.to_string()).join("0");
        let mut corrupted = chunk.clone();
        corrupted[0] ^= 1;
        std::fs::write(&chunk_path, corrupted)?;
        assert!(
            member
                .download_attachment(route_id, &descriptor, Vec::new())
                .await
                .is_err()
        );
        std::fs::write(chunk_path, chunk)?;
        if route == &public {
            for _ in 0..9 {
                let staged = member
                    .stage_attachment(
                        route_id,
                        marker.len() as u64,
                        "rejected.txt".into(),
                        "text/plain".into(),
                        marker.as_slice(),
                    )
                    .await?;
                let attachment = member.resume_attachment(staged).await?;
                deny_channel(&service, route, Permission::SendMessages).await?;
                let failed = member
                    .stage_send_with_attachments(route, "rejected attachment", vec![attachment])
                    .await?;
                let failure = member
                    .flush()
                    .await
                    .expect_err("send override must reject the message");
                assert_eq!(
                    failure
                        .downcast_ref::<ApiFailure>()
                        .map(|e| e.status.as_u16()),
                    Some(403)
                );
                assert!(member.staged_attachment_ids().await?.is_empty());
                assert_eq!(
                    member
                        .history_window(route, None, 30)
                        .await?
                        .outgoing
                        .get(&failed),
                    Some(&cords_client_core::client::OutgoingState::Rejected)
                );
                sqlx::query("UPDATE channel_access_policy SET overrides='{}' WHERE channel_id=$1")
                    .bind(route)
                    .execute(service.0.store.pool())
                    .await?;
                let _ = member.cancel_attachment(staged).await;
            }
            drop(member);
            member = Client::open(
                &root.path().join("member"),
                &migrations,
                Some(b"synthetic member attachment vault"),
                Some(&ca),
            )
            .await?;
            assert!(member.staged_attachment_ids().await?.is_empty());
        }
        deny_channel(&service, route, Permission::ReadMessages).await?;
        assert!(
            member
                .download_attachment(route_id, &descriptor, Vec::new())
                .await
                .is_err()
        );
        super::super::attachments::collect(&service).await?;
        assert!(!blobs.join(pending.object_id.to_string()).exists());
        assert!(blobs.join(descriptor.object_id.to_string()).exists());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and TLS"]
async fn attachment_capable_client_preserves_text_without_server_feature() -> Result<()> {
    use cords_client_core::client::Client;
    let (service, directory, code) = fixture_with_state(false).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let ca = directory.path().join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let mut client = Client::open(
        &directory.path().join("client"),
        &migrations,
        Some(b"synthetic compatibility vault"),
        Some(&ca),
    )
    .await?;
    client.trust(&tls.origin).await?;
    client.claim_ownership(&code).await?;
    assert!(!client.supports_attachments());
    let route = client
        .create_channel_with_mode("text compatibility", ConfidentialityMode::Public)
        .await?;
    activate_candidate(&service).await?;
    let id = client
        .send(&route, "ordinary text without attachments")
        .await?;
    assert!(
        client
            .history(&route)
            .await?
            .iter()
            .any(|message| message.message_id == id)
    );
    let error = client
        .stage_attachment(
            route.parse()?,
            0,
            "fixture.bin".into(),
            "application/octet-stream".into(),
            &[][..],
        )
        .await
        .expect_err("a missing feature must prevent attachment staging");
    assert!(
        error
            .to_string()
            .contains("CORDS_ATTACHMENT_FORMAT_REQUIRED")
    );
    assert!(client.staged_attachment_ids().await?.is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "requires two disposable PostgreSQL databases and separate TLS endpoints"]
async fn attachments_reject_foreign_server_bindings_over_tls() -> Result<()> {
    use cords_client_core::client::Client;
    use cords_protocol::attachments::{
        ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1, AttachmentUploadV1,
    };
    use uuid::Uuid;

    let (left, left_dir, left_code) = fixture_in_database().await?;
    let (right, right_dir, right_code) = fixture_in_database().await?;
    let left = left.with_attachment_blobs(crate::attachment_blobs::LocalAttachmentBlobs::new(
        left_dir.path().join("blobs"),
    )?);
    let right = right.with_attachment_blobs(crate::attachment_blobs::LocalAttachmentBlobs::new(
        right_dir.path().join("blobs"),
    )?);
    assert_ne!(left.0.identity.server_id(), right.0.identity.server_id());
    let left_cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let right_cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let left_tls = https_fixture(&left, &left_cert).await?;
    let right_tls = https_fixture(&right, &right_cert).await?;
    let left_ca = left_dir.path().join("ca.pem");
    let right_ca = right_dir.path().join("ca.pem");
    std::fs::write(&left_ca, left_cert.cert.pem())?;
    std::fs::write(&right_ca, right_cert.cert.pem())?;
    let migrations =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let mut a = Client::open(
        &left_dir.path().join("client"),
        &migrations,
        Some(b"synthetic server A vault"),
        Some(&left_ca),
    )
    .await?;
    let mut b = Client::open(
        &right_dir.path().join("client"),
        &migrations,
        Some(b"synthetic server B vault"),
        Some(&right_ca),
    )
    .await?;
    a.trust(&left_tls.origin).await?;
    a.claim_ownership(&left_code).await?;
    b.trust(&right_tls.origin).await?;
    b.claim_ownership(&right_code).await?;
    let (observer, contact) = identity()?;
    let observer = join(&right, &observer, contact).await?;
    let left_route = a
        .create_channel_with_mode("left attachment route", ConfidentialityMode::Public)
        .await?;
    let right_route = b
        .create_channel_with_mode("right attachment route", ConfidentialityMode::Public)
        .await?;
    activate_candidate(&left).await?;
    activate_candidate(&right).await?;
    let source = a
        .upload_attachment(
            left_route.parse()?,
            1,
            "a.bin".into(),
            "application/octet-stream".into(),
            &[42][..],
        )
        .await?;
    let sent = a
        .stage_send_with_attachments(&left_route, "server A fixture", vec![source.clone()])
        .await?;
    assert!(!sent.is_empty());
    a.flush().await?;
    let http = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_der(right_cert.cert.der())?)
        .build()?;
    let url = format!("{}/api/v1/attachments", right_tls.origin);
    let reservation = a
        .reserve_attachment(&AttachmentUploadV1 {
            format: 1,
            route_id: left_route.parse()?,
            upload_id: Uuid::now_v7(),
            ciphertext_len: 17,
            server_id: left.0.identity.server_id(),
        })
        .await?;
    let foreign = AttachmentUploadV1 {
        route_id: right_route.parse()?,
        ..reservation.upload
    };
    assert_eq!(
        http.post(&url)
            .bearer_auth(&observer.token)
            .header(ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1)
            .json(&foreign)
            .send()
            .await?
            .status(),
        StatusCode::FORBIDDEN
    );
    for suffix in [String::new(), "/0".into()] {
        assert_eq!(
            http.get(format!("{url}/{}{suffix}", source.object_id))
                .bearer_auth(&observer.token)
                .header(ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1)
                .send()
                .await?
                .status(),
            StatusCode::FORBIDDEN
        );
    }
    let local = b
        .upload_attachment(
            right_route.parse()?,
            1,
            "b.bin".into(),
            "application/octet-stream".into(),
            &[43][..],
        )
        .await?;
    // Use an existing local object identifier with a foreign binding. The
    // reservation is otherwise complete and belongs to the submitting device.
    let mut collision = local.clone();
    collision.server_id.clone_from(&source.server_id);
    let rejected = b
        .stage_send_with_attachments(&right_route, "foreign descriptor", vec![collision])
        .await?;
    assert!(b.flush().await.is_err());
    let events: Vec<RouteEvent> = http
        .get(format!(
            "{}/api/v1/routes/{right_route}/events",
            right_tls.origin
        ))
        .bearer_auth(&observer.token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert!(
        events.is_empty(),
        "foreign descriptor produced a relay event"
    );
    assert!(!rejected.is_empty());
    b.stage_send_with_attachments(&right_route, "server B control", vec![local.clone()])
        .await?;
    b.flush().await?;
    let mut control = Vec::new();
    b.download_attachment(right_route.parse()?, &local, &mut control)
        .await?;
    assert_eq!(control, [43]);
    let foreign_bytes = std::fs::read(
        left_dir
            .path()
            .join("blobs")
            .join(source.object_id.to_string())
            .join("0"),
    )?;
    let local_path = right_dir
        .path()
        .join("blobs")
        .join(local.object_id.to_string())
        .join("0");
    let original = std::fs::read(&local_path)?;
    std::fs::write(&local_path, foreign_bytes)?;
    let mut substitution = source;
    substitution.object_id = local.object_id;
    substitution.server_id = local.server_id;
    let mut staging = Vec::new();
    let result = b
        .download_attachment(right_route.parse()?, &substitution, &mut staging)
        .await;
    std::fs::write(local_path, original)?;
    assert!(result.is_err());
    assert!(staging.is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and authenticated TLS"]
async fn attachment_quota_and_live_send_revocation_over_tls() -> Result<()> {
    use cords_protocol::attachments::{
        ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1, AttachmentManifestV1,
        AttachmentUploadV1,
    };
    use uuid::Uuid;

    let (service, _directory) = fixture().await?;
    let storage = tempfile::tempdir()?;
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(storage.path().to_path_buf())?,
    );
    let (owner_id, contact) = identity()?;
    let owner = grant_fixture_owner(&service, join(&service, &owner_id, contact).await?).await?;
    let (member_id, contact) = identity()?;
    let member = join(&service, &member_id, contact).await?;
    let mut routes = Vec::new();
    for _ in 0..2 {
        let route = create_channel(
            State(service.clone()),
            headers(&owner)?,
            Json(ChannelCreate {
                name: id(),
                confidentiality_mode: ConfidentialityMode::Public,
                idempotency_key: id(),
            }),
        )
        .await?
        .0;
        routes.push(Uuid::parse_str(&route)?);
    }
    activate_candidate(&service).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let http = reqwest::Client::builder()
        .default_headers(reqwest::header::HeaderMap::from_iter([(
            reqwest::header::HeaderName::from_static(ATTACHMENT_FEATURE_HEADER),
            reqwest::header::HeaderValue::from_static(ATTACHMENT_FORMAT_HEADER_V1),
        )]))
        .add_root_certificate(reqwest::Certificate::from_der(certificate.cert.der())?)
        .timeout(Duration::from_secs(15))
        .build()?;
    let url = format!("{}/api/v1/attachments", tls.origin);
    let requests = (0..9).map(|index| {
        http.post(&url)
            .bearer_auth(&member.token)
            .json(&AttachmentUploadV1 {
                server_id: service.0.identity.server_id(),
                format: 1,
                route_id: routes[index % routes.len()],
                upload_id: Uuid::now_v7(),
                ciphertext_len: 17,
            })
            .send()
    });
    let mut allowed = Vec::new();
    let mut limited = 0;
    for response in futures_util::future::join_all(requests).await {
        let response = response?;
        match response.status() {
            StatusCode::OK => allowed.push(response.json::<AttachmentManifestV1>().await?),
            StatusCode::TOO_MANY_REQUESTS => limited += 1,
            status => anyhow::bail!("unexpected reservation status {status}"),
        }
    }
    assert_eq!((allowed.len(), limited), (8, 1));
    let quota_upload = || AttachmentUploadV1 {
        server_id: service.0.identity.server_id(),
        format: 1,
        route_id: routes[0],
        upload_id: Uuid::now_v7(),
        ciphertext_len: 104_864_000,
    };
    for _ in 0..10 {
        let object: AttachmentManifestV1 = http
            .post(&url)
            .bearer_auth(&owner.token)
            .json(&quota_upload())
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        assert_eq!(
            http.delete(format!("{url}/{}", object.object_id))
                .bearer_auth(&owner.token)
                .send()
                .await?
                .status(),
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        http.post(&url)
            .bearer_auth(&owner.token)
            .json(&quota_upload())
            .send()
            .await?
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    super::super::attachments::collect(&service).await?;
    assert_eq!(
        http.post(&url)
            .bearer_auth(&owner.token)
            .json(&quota_upload())
            .send()
            .await?
            .status(),
        StatusCode::OK
    );
    // The owner has one open reservation. Cancelled rows still consume
    // storage even when each ciphertext is only a few bytes.
    let pool = service.0.store.pool();
    let seed = |n: i32| {
        sqlx::query(
        "INSERT INTO attachment_reservations
         (object_id, upload_id, route_id, uploader_device_id, format, ciphertext_len, created_at, expires_at, cancelled)
         SELECT gen_random_uuid(), gen_random_uuid(), route_id, uploader_device_id, 1, 17, 1, 2, TRUE
         FROM (SELECT route_id, uploader_device_id FROM attachment_reservations
               WHERE ciphertext_len=104864000 LIMIT 1) owner_row CROSS JOIN generate_series(1,$1)"
    ).bind(n).execute(pool)
    };
    seed(126).await?;
    let tiny = || AttachmentUploadV1 {
        ciphertext_len: 17,
        ..quota_upload()
    };
    let reserve = |upload: &AttachmentUploadV1| {
        http.post(&url)
            .bearer_auth(&owner.token)
            .json(upload)
            .send()
    };
    let left = tiny();
    let right = tiny();
    let (a, b) = tokio::join!(reserve(&left), reserve(&right));
    let (a, b) = (a?, b?);
    let (winner, replay, loser) = if a.status().is_success() {
        (a, &left, b)
    } else {
        (b, &right, a)
    };
    assert_eq!(winner.status(), StatusCode::OK);
    assert_eq!(loser.status(), StatusCode::TOO_MANY_REQUESTS);
    let manifest = winner.json::<AttachmentManifestV1>().await?;
    assert_eq!(
        reserve(replay)
            .await?
            .json::<AttachmentManifestV1>()
            .await?,
        manifest
    );
    assert_eq!(
        reserve(&tiny()).await?.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    super::super::attachments::collect(&service).await?;
    assert_eq!(reserve(&tiny()).await?.status(), StatusCode::OK);

    let active = &allowed[0];
    // Fill only the disposable database with synthetic tiny metadata from
    // another uploader. The owner's own byte and slot limits still have room.
    sqlx::query(
        "INSERT INTO attachment_reservations
         (object_id, upload_id, route_id, uploader_device_id, format, ciphertext_len, created_at, expires_at, cancelled)
         SELECT gen_random_uuid(), gen_random_uuid(), route_id, uploader_device_id, 1, 17, 1, 2, TRUE
         FROM attachment_reservations CROSS JOIN generate_series(1,4096-(SELECT count(*) FROM attachment_reservations))
         WHERE object_id=$1::text::uuid"
    ).bind(active.object_id.to_string()).execute(pool).await?;
    assert_eq!(
        reserve(&tiny()).await?.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    super::super::attachments::collect(&service).await?;
    assert_eq!(reserve(&tiny()).await?.status(), StatusCode::OK);
    let path = format!("{url}/{}", active.object_id);
    let chunk = format!("{path}/0");
    assert_eq!(
        http.put(&chunk)
            .bearer_auth(&member.token)
            .body(vec![1; 17])
            .send()
            .await?
            .status(),
        StatusCode::NO_CONTENT
    );
    deny_channel(
        &service,
        &active.upload.route_id.to_string(),
        Permission::SendMessages,
    )
    .await?;
    assert_eq!(
        http.put(&chunk)
            .bearer_auth(&member.token)
            .body(vec![1; 17])
            .send()
            .await?
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        http.post(format!("{path}/finalize"))
            .bearer_auth(&member.token)
            .send()
            .await?
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        http.post(&url)
            .bearer_auth(&member.token)
            .json(&active.upload)
            .send()
            .await?
            .status(),
        StatusCode::FORBIDDEN
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn attachment_cleanup_advances_past_failures_and_reclaims_abandoned_chunks() -> Result<()> {
    use super::super::attachments::collect_batch;
    use std::fs;
    use uuid::Uuid;

    let (service, directory) = fixture().await?;
    let root = directory.path().join("blobs");
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(root.clone())?,
    );
    let (identity, contact) = identity()?;
    let owner = grant_fixture_owner(&service, join(&service, &identity, contact).await?).await?;
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            name: id(),
            confidentiality_mode: ConfidentialityMode::Public,
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    let pool = service.0.store.pool();
    let device: String = sqlx::query_scalar("SELECT device_id FROM memberships LIMIT 1")
        .fetch_one(pool)
        .await?;
    let count = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM attachment_reservations").fetch_one(pool)
    };
    let mut failed = Vec::new();
    let mut cursor = None;
    for cycle in 0..4 {
        for i in 0..48 {
            let object = Uuid::now_v7().to_string();
            // Expired partial uploads, cancelled objects and associations whose
            // referenced event has already been removed by retention.
            sqlx::query(
                "INSERT INTO attachment_reservations
                 (object_id,upload_id,route_id,uploader_device_id,format,ciphertext_len,
                  created_at,expires_at,cancelled,sealed_at,associated_at)
                 VALUES ($1::text::uuid,$1::text::uuid,$2,$3,1,17,1,$4,$5,$6,$6)",
            )
            .bind(&object)
            .bind(&route)
            .bind(&device)
            .bind(if i % 3 == 0 {
                i64::from(i + 3)
            } else {
                i64::MAX
            })
            .bind(i % 3 == 1)
            .bind((i % 3 == 2).then_some(2_i64))
            .execute(pool)
            .await?;
            let path = root.join(object);
            if cycle == 0 && i % 3 == 0 {
                // An undeletable directory entry. All sixteen oldest objects fail.
                fs::write(&path, b"unavailable")?;
                failed.push(path);
            } else if i != 47 {
                fs::create_dir(&path)?;
                fs::write(path.join("0"), [9; 17])?;
                fs::write(path.join(".partial"), [4; 7])?;
            }
        }
        assert_eq!(count().await?, 48);
        let bad = cycle == 0;
        assert_eq!(collect_batch(&service, &mut cursor).await.is_err(), bad);
        assert_eq!(count().await?, if bad { 48 } else { 32 });
        collect_batch(&service, &mut cursor).await?;
        collect_batch(&service, &mut cursor).await?;
        assert_eq!(count().await?, if bad { 16 } else { 0 });
        assert_eq!(fs::read_dir(&root)?.count(), failed.len());
        for path in failed.drain(..) {
            fs::remove_file(path)?;
        }
        collect_batch(&service, &mut cursor).await?;
        assert!(cursor.is_none());
        collect_batch(&service, &mut cursor).await?;
        assert_eq!(count().await?, 0);
        assert_eq!(fs::read_dir(&root)?.count(), 0);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and authenticated TLS"]
async fn attachment_global_quota_serializes_accounts_over_tls() -> Result<()> {
    use cords_protocol::attachments::{
        ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1, AttachmentManifestV1,
        AttachmentUploadV1, ChunkLayout,
    };
    use uuid::Uuid;

    let (service, directory) = fixture().await?;
    let service = service.with_attachment_blobs(
        crate::attachment_blobs::LocalAttachmentBlobs::new(directory.path().join("blobs"))?,
    );
    let (owner_id, contact) = identity()?;
    let owner = grant_fixture_owner(&service, join(&service, &owner_id, contact).await?).await?;
    let (member_id, contact) = identity()?;
    let member = join(&service, &member_id, contact).await?;
    let public = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            name: "global public quota".into(),
            confidentiality_mode: ConfidentialityMode::Public,
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    let encrypted = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            name: "global encrypted quota".into(),
            confidentiality_mode: ConfidentialityMode::Encrypted,
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    activate_candidate(&service).await?;
    // Seed reserved capacity without allocating 20 GiB on the shared host.
    // The final competing reservations and their reclamation use real HTTP.
    let mut tx = service.0.store.pool().begin().await?;
    for account in 0..21 {
        let device = format!("global-quota-fixture-{account}");
        sqlx::query(
            "INSERT INTO device_contacts(device_id,account_id,contact) VALUES ($1,$1,'{}')",
        )
        .bind(&device)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO memberships(device_id,credential) VALUES ($1,'{}')")
            .bind(&device)
            .execute(&mut *tx)
            .await?;
        let count = if account == 20 { 4 } else { 10 };
        for _ in 0..count {
            sqlx::query("INSERT INTO attachment_reservations(object_id,upload_id,route_id,uploader_device_id,format,ciphertext_len,created_at,expires_at) VALUES ($1::text::uuid,$2::text::uuid,$3,$4,1,104864000,$5,$5+3600)")
                .bind(id()).bind(id()).bind(&public).bind(&device).bind(int(now()?)?).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let http = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_der(certificate.cert.der())?)
        .timeout(Duration::from_secs(15))
        .build()?;
    let url = format!("{}/api/v1/attachments", tls.origin);
    let make_request = |route_id, upload_id| AttachmentUploadV1 {
        format: 1,
        server_id: service.0.identity.server_id(),
        route_id,
        upload_id,
        ciphertext_len: ChunkLayout::new(50 * 1024 * 1024)
            .expect("50 MiB fits")
            .ciphertext_len(),
    };
    let first = make_request(Uuid::parse_str(&public)?, Uuid::now_v7());
    let second = make_request(Uuid::parse_str(&encrypted)?, Uuid::now_v7());
    let reserve = |token: &str, upload: &AttachmentUploadV1| {
        http.post(&url)
            .bearer_auth(token)
            .header(ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1)
            .json(upload)
            .send()
    };
    let (left, right) = tokio::join!(
        reserve(&member.token, &first),
        reserve(&owner.token, &second)
    );
    let (left, right) = (left?, right?);
    let (winner, token, winning_request, loser, losing_request) = if left.status() == StatusCode::OK
    {
        assert_eq!(right.status(), StatusCode::TOO_MANY_REQUESTS);
        (left, &member.token, &first, &owner.token, &second)
    } else {
        assert_eq!(left.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(right.status(), StatusCode::OK);
        (right, &owner.token, &second, &member.token, &first)
    };
    let winner: AttachmentManifestV1 = winner.json().await?;
    let replay: AttachmentManifestV1 = reserve(token, winning_request)
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(winner, replay);
    // Restart the listener and recreate the service with the same database and
    // identity. No in-memory quota state is carried over.
    let restarted = Service::with_policy(
        service.0.store.clone(),
        service.0.identity.clone(),
        60,
        900,
        service.0.join_policy,
    )?
    .with_attachment_blobs(crate::attachment_blobs::LocalAttachmentBlobs::new(
        directory.path().join("blobs"),
    )?);
    let restarted_tls = https_fixture(&restarted, &certificate).await?;
    assert_eq!(
        http.post(format!("{}/api/v1/attachments", restarted_tls.origin))
            .bearer_auth(loser)
            .header(ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1)
            .json(losing_request)
            .send()
            .await?
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        http.delete(format!("{url}/{}", winner.object_id))
            .bearer_auth(token)
            .header(ATTACHMENT_FEATURE_HEADER, ATTACHMENT_FORMAT_HEADER_V1)
            .send()
            .await?
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        reserve(loser, losing_request).await?.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    super::super::attachments::collect(&service).await?;
    assert_eq!(
        reserve(loser, losing_request).await?.status(),
        StatusCode::OK
    );
    let additional = make_request(winning_request.route_id, Uuid::now_v7());
    assert_eq!(
        reserve(token, &additional).await?.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    let now = int(now()?)?;
    sqlx::query("UPDATE attachment_reservations SET created_at=$1-2,expires_at=$1-1 WHERE object_id=(SELECT object_id FROM attachment_reservations WHERE uploader_device_id='global-quota-fixture-0' ORDER BY object_id LIMIT 1)")
        .bind(now).execute(service.0.store.pool()).await?;
    assert_eq!(
        reserve(token, &additional).await?.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    super::super::attachments::collect(&service).await?;
    assert_eq!(reserve(token, &additional).await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and independent TLS/MLS clients"]
async fn policy_loss_completes_real_mls_removal_and_requires_fresh_enrollment() -> Result<()> {
    use cords_client_core::client::{ApiFailure, Client, OutgoingState};
    let (service, _directory, code) = fixture_with_state(false).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let root = tempfile::tempdir()?;
    let ca = root.path().join("test-ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let pass = b"independent role-loss acceptance vault";
    let mut owner = Client::open(
        &root.path().join("owner"),
        &migrations,
        Some(pass),
        Some(&ca),
    )
    .await?;
    let mut member = Client::open(
        &root.path().join("member"),
        &migrations,
        Some(pass),
        Some(&ca),
    )
    .await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    member.trust(&tls.origin).await?;
    member.authenticate().await?;
    let device = member.status().device_id;
    let account = member.status().account_id;
    let affected = owner.create_channel("affected encrypted route").await?;
    let unaffected = owner.create_channel("unaffected encrypted route").await?;
    for route in [&affected, &unaffected] {
        member.publish_key_package().await?;
        owner.add_member(route, &device).await?;
        member.join_channel(route).await?;
        owner.send(route, "before policy loss").await?;
        member.sync_route(route).await?;
    }
    activate_candidate(&service).await?;
    let sid = member.status().server_id;
    member.channels().await?;
    member.effective_actions(None).await?;
    for route in [&affected, &unaffected] {
        member.effective_actions(Some(route)).await?;
    }
    assert_eq!(member.server_activity(&sid), (2, 0));
    let pending = member.channel_activity(&sid, &affected).first;
    let mut find =
        member.search_local(&unaffected, true, "before policy loss", "", false, false)?;
    while find.scanning() {
        find.step(&member, &unaffected).await?;
    }
    assert_eq!(find.hits(&member, &unaffected).len(), 2);
    deny_channel(&service, &unaffected, Permission::SendMessages).await?;
    let rejected_id = member
        .stage_send(&unaffected, "definitively refused")
        .await?;
    let staged = member.history_window(&unaffected, None, 10).await?;
    assert_eq!(
        staged.outgoing.get(&rejected_id),
        Some(&OutgoingState::Pending)
    );
    let refused = member
        .flush()
        .await
        .expect_err("send override must reject the application upload");
    assert_eq!(
        refused
            .downcast_ref::<ApiFailure>()
            .map(|failure| failure.status.as_u16()),
        Some(403)
    );
    let window = member.history_window(&unaffected, None, 10).await?;
    let rejected = window
        .messages
        .iter()
        .find(|message| message.body == "definitively refused")
        .context("missing failed local message")?
        .message_id
        .clone();
    assert_eq!(rejected, rejected_id);
    assert_eq!(
        window.outgoing.get(&rejected),
        Some(&OutgoingState::Rejected)
    );
    sqlx::query("UPDATE channel_access_policy SET overrides='{}' WHERE channel_id=$1")
        .bind(&unaffected)
        .execute(service.0.store.pool())
        .await?;
    member.flush().await?;
    owner.sync_route(&unaffected).await?;
    assert!(
        !owner
            .history(&unaffected)
            .await?
            .iter()
            .any(|message| message.message_id == rejected)
    );
    let marker = Role {
        id: id(),
        name: "policy marker".into(),
        color: "#83bdd9".into(),
        description: String::new(),
        priority: 10,
        permissions: [].into(),
        mentionable: false,
    };
    owner
        .change_role_policy(&request(
            0,
            RoleChange::PutRole {
                role: marker.clone(),
            },
        ))
        .await?;
    owner
        .change_role_policy(&request(
            1,
            RoleChange::AssignRole {
                account_id: account.clone(),
                role_id: marker.id.clone(),
            },
        ))
        .await?;
    let editor = owner.channel_overrides(&affected).await?;
    assert_eq!(editor.revision, 2);
    assert!(editor.editable.contains(&marker.id));
    assert!(member.channel_overrides(&affected).await.is_err());
    owner
        .change_role_policy(&request(
            2,
            RoleChange::SetChannelOverride {
                channel_id: affected.clone(),
                role_id: marker.id,
                rule: cords_protocol::roles::Override {
                    allow: [].into(),
                    deny: [Permission::ReadMessages].into(),
                },
            },
        ))
        .await?;
    assert_eq!(member.role_catalog().await?.revision, 3);
    assert!(
        owner
            .effective_actions(None)
            .await?
            .permissions
            .contains(&Permission::ManageRoles)
    );
    assert_eq!(member.account_roles(&account).await?.role_ids.len(), 1);
    let actions = member.effective_actions(None).await?;
    assert!(actions.active && actions.channel_id.is_none());
    assert!(!actions.permissions.contains(&Permission::ManageRoles));
    assert!(
        actions
            .permissions
            .iter()
            .all(|permission| !permission.channel_scoped())
    );
    let scoped = member.effective_actions(Some(&affected)).await?;
    assert!(!scoped.permissions.contains(&Permission::ReadMessages));
    assert!(!scoped.permissions.contains(&Permission::CommitMls));
    member.effective_actions(Some(&unaffected)).await?;
    assert!(find.hits(&member, &unaffected).is_empty());
    assert!(
        member
            .search_local(&affected, false, "before", "", false, false)
            .is_err()
    );
    assert_eq!(member.channel_activity(&sid, &affected).unread, 0);
    assert_eq!(member.server_activity(&sid), (1, 0));
    assert!(
        member
            .mark_read(&account, &sid, &affected, &pending)
            .await
            .is_err()
    );
    member.channels().await?;
    assert_eq!(member.server_activity(&sid), (1, 0));
    assert!(member.sync_route(&affected).await.is_err());
    owner
        .send(&unaffected, "unaffected route continues")
        .await?;
    member.sync_route(&unaffected).await?;
    let blocked = owner
        .send(&affected, "must not enter old epoch")
        .await
        .err()
        .context("missing send fence")?;
    assert!(
        format!("{blocked:#}").contains("CORDS_CHANNEL_REMOVAL_PENDING"),
        "unexpected send failure: {blocked:#}"
    );
    // A definite refusal must not leave an outbox item blocking control work.
    let removals = owner.pending_removals(&affected).await?;
    assert!(matches!(
        removals.as_slice(),
        [cords_protocol::messaging::PolicyRemoval::ServerPolicy { .. }]
    ));
    owner.remove_member(&affected, &device).await?;
    assert!(owner.pending_removals(&affected).await?.is_empty());
    let stale = owner
        .retry_last()
        .await
        .err()
        .context("stale MLS ciphertext was accepted")?;
    assert!(format!("{stale:#}").contains("CORDS_MLS_EPOCH_CONFLICT"));
    owner.send(&affected, "protected new epoch").await?;
    // Regrant restores account eligibility, never the removed leaf or old history.
    sqlx::query("UPDATE channel_access_policy SET overrides='{}' WHERE channel_id=$1")
        .bind(&affected)
        .execute(service.0.store.pool())
        .await?;
    assert!(member.sync_route(&affected).await.is_err());
    member.shutdown().await;
    owner.shutdown().await;
    let mut owner = Client::open(
        &root.path().join("owner"),
        &migrations,
        Some(pass),
        Some(&ca),
    )
    .await?;
    let mut member = Client::open(
        &root.path().join("member"),
        &migrations,
        Some(pass),
        Some(&ca),
    )
    .await?;
    assert_eq!(
        member
            .history_window(&unaffected, None, 10)
            .await?
            .outgoing
            .get(&rejected),
        Some(&OutgoingState::Rejected)
    );
    sqlx::query("UPDATE role_policy SET revision=2 WHERE singleton=TRUE")
        .execute(service.0.store.pool())
        .await?;
    let rollback = member
        .role_catalog()
        .await
        .err()
        .context("known policy rollback was accepted after restart")?;
    assert!(format!("{rollback:#}").contains("CORDS_ROLE_POLICY_ROLLBACK"));
    sqlx::query("UPDATE role_policy SET revision=3,active=FALSE WHERE singleton=TRUE")
        .execute(service.0.store.pool())
        .await?;
    let downgrade = owner
        .role_catalog()
        .await
        .err()
        .context("enforcement downgrade was accepted")?;
    assert!(format!("{downgrade:#}").contains("CORDS_ROLE_POLICY_DOWNGRADE"));
    sqlx::query("UPDATE role_policy SET active=TRUE WHERE singleton=TRUE")
        .execute(service.0.store.pool())
        .await?;
    assert!(member.sync_route(&affected).await.is_err());
    owner.send(&affected, "restart preserves exclusion").await?;
    member.publish_key_package().await?;
    owner.add_member(&affected, &device).await?;
    member.join_channel(&affected).await?;
    member.channels().await?;
    member.effective_actions(Some(&affected)).await?;
    assert_eq!(member.channel_activity(&sid, &affected).first, pending);
    let resumed = owner
        .send(&affected, "fresh enrollment resumes delivery")
        .await?;
    let received = member.sync_route(&affected).await?;
    assert!(
        received
            .messages
            .iter()
            .any(|message| message.message_id == resumed)
    );
    let excluded: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channel_device_exclusions WHERE channel_id=$1 AND device_id=$2)")
        .bind(&affected).bind(&device).fetch_one(service.0.store.pool()).await?;
    assert!(!excluded);
    // Explicitly delegated group management can remove the owner's leaf without
    // changing the owner's independent policy/recovery authority.
    let manager = Role {
        id: id(),
        name: "group manager".into(),
        color: "#123456".into(),
        description: String::new(),
        priority: 20,
        permissions: [Permission::ManageChannel, Permission::ManageChannelMembers].into(),
        mentionable: false,
    };
    owner
        .change_role_policy(&request(
            3,
            RoleChange::PutRole {
                role: manager.clone(),
            },
        ))
        .await?;
    owner
        .change_role_policy(&request(
            4,
            RoleChange::AssignRole {
                account_id: account.clone(),
                role_id: manager.id,
            },
        ))
        .await?;
    // A requester can disappear after reserving a removal. Any other current
    // committer receives immutable, server-signed evidence and can finish it.
    let mut tx = service.0.store.pool().begin().await?;
    let abandoned = lifecycle::reserve_removal(
        &mut tx,
        &affected,
        &device,
        &owner.status().device_id,
        owner
            .cached_channels()
            .into_iter()
            .find(|channel| channel.channel_id == affected)
            .context("affected route")?
            .epoch as i64,
    )
    .await?;
    tx.commit().await?;
    member
        .remove_member(&affected, &owner.status().device_id)
        .await?;
    assert!(member.pending_removals(&affected).await?.is_empty());
    let cancelled: bool = sqlx::query_scalar("SELECT cancelled FROM roster_operations WHERE id=$1")
        .bind(&abandoned.operation_id)
        .fetch_one(service.0.store.pool())
        .await?;
    assert!(cancelled);
    assert!(owner.sync_route(&affected).await.is_err());
    let mut default = owner
        .role_catalog()
        .await?
        .roles
        .into_iter()
        .find(|role| role.id == cords_protocol::roles::DEFAULT_ROLE)
        .context("default role")?;
    assert!(default.permissions.remove(&Permission::ReadMessages));
    owner
        .change_role_policy(&request(5, RoleChange::PutRole { role: default }))
        .await?;
    let candidates = owner.recovery_candidates("").await?;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.predecessor.value.channel_id == affected)
        .context("unrecoverable original metadata")?;
    assert!(!candidate.committer_available);
    assert!(
        candidates.iter().any(
            |candidate| candidate.predecessor.value.channel_id == unaffected
                && candidate.committer_available
        )
    );
    let successor = owner
        .recover_channel(candidate, "fresh recovered encrypted group")
        .await?;
    assert_ne!(successor, affected);
    owner.send(&successor, "fresh recovery keys").await?;
    assert!(member.join_channel(&successor).await.is_err());
    let archived = owner
        .archived_channel_history(&owner.status().server_id, &affected)
        .await?;
    assert!(!archived.is_empty());
    let old_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM welcomes WHERE channel_id=$1 AND device_id=$2")
            .bind(&successor)
            .bind(&device)
            .fetch_one(service.0.store.pool())
            .await?;
    assert_eq!(
        old_count, 0,
        "recovery must not transfer old membership or Welcome material"
    );
    // Restart the real router in separate OS processes against the same durable
    // schema and server identity. This is candidate-service process acceptance;
    // final packaged-server startup remains an independent gate.
    let address = tls.origin.replace("https://localhost:", "127.0.0.1:");
    owner.shutdown().await;
    member.shutdown().await;
    drop(tls);
    tokio::task::yield_now().await;
    let schema: String = sqlx::query_scalar("SELECT current_schema()")
        .fetch_one(service.0.store.pool())
        .await?;
    let process_config = root.path().join("server-process.json");
    let config = RecoveryProcessConfig {
        schema,
        identity: _directory.path().join("server.key"),
        address,
        certificate: certificate.cert.der().to_vec(),
        key: certificate.signing_key.serialize_der(),
    };
    std::fs::write(&process_config, serde_json::to_vec(&config)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&process_config, std::fs::Permissions::from_mode(0o600))?;
    }
    let mut server = RecoveryProcess::start(&process_config).await?;
    let mut owner = Client::open(
        &root.path().join("owner"),
        &migrations,
        Some(pass),
        Some(&ca),
    )
    .await?;
    owner
        .send(&successor, "durable fresh group after restart")
        .await?;
    owner.shutdown().await;
    server.stop()?;
    let mut server = RecoveryProcess::start(&process_config).await?;
    let mut owner = Client::open(
        &root.path().join("owner"),
        &migrations,
        Some(pass),
        Some(&ca),
    )
    .await?;
    assert!(owner.effective_actions(None).await?.active);
    owner
        .send(&successor, "delivery after separate server-process restart")
        .await?;
    assert!(owner.pending_removals(&successor).await?.is_empty());
    assert!(
        !owner
            .archived_channel_history(&owner.status().server_id, &affected)
            .await?
            .is_empty()
    );
    let audit: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM channel_recovery_audit WHERE predecessor_id=$1 AND successor_id=$2",
    )
    .bind(&affected)
    .bind(&successor)
    .fetch_one(service.0.store.pool())
    .await?;
    assert_eq!(audit, 1);
    owner.shutdown().await;
    server.stop()?;
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct RecoveryProcessConfig {
    schema: String,
    identity: std::path::PathBuf,
    address: String,
    certificate: Vec<u8>,
    key: Vec<u8>,
}

struct RecoveryProcess(Option<std::process::Child>);
impl Drop for RecoveryProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            // Panic cleanup only. The successful path uses checked stop/reap.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl RecoveryProcess {
    async fn start(config: &std::path::Path) -> Result<Self> {
        let ready = config.with_extension("ready");
        if ready.exists() {
            std::fs::remove_file(&ready)?;
        }
        let log_path = config.with_extension("log");
        let log = std::fs::File::create(&log_path)?;
        let child = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "messaging::tests::enforced_roles::role_recovery_process_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env("CORDS_ROLE_CHILD_CONFIG", config)
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        let mut server = Self(Some(child));
        for _ in 0..200 {
            if ready.exists() {
                return Ok(server);
            }
            if let Some(status) = server
                .0
                .as_mut()
                .context("missing owned child")?
                .try_wait()?
            {
                anyhow::bail!(
                    "Candidate server child exited {status}; inspect {}",
                    log_path.display()
                );
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        anyhow::bail!(
            "Candidate server child did not become ready; inspect {}",
            log_path.display()
        );
    }
    fn stop(&mut self) -> Result<()> {
        let child = self.0.as_mut().context("owned server already stopped")?;
        child
            .kill()
            .context("stop owned candidate server process")?;
        child
            .wait()
            .context("reap owned candidate server process")?;
        self.0.take();
        Ok(())
    }
}

#[tokio::test]
#[ignore = "manual child-process harness; invoked only by the independent TLS/MLS test"]
async fn role_recovery_process_fixture() -> Result<()> {
    let path = std::path::PathBuf::from(
        std::env::var("CORDS_ROLE_CHILD_CONFIG")
            .context("manual child fixture requires its private configuration")?,
    );
    let config: RecoveryProcessConfig = serde_json::from_slice(&std::fs::read(&path)?)?;
    anyhow::ensure!(
        config.schema.starts_with("cords_test_")
            && config
                .schema
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
        "invalid disposable schema"
    );
    let url = std::env::var("CORDS_TEST_DATABASE_URL")?;
    let options = sqlx::postgres::PgConnectOptions::from_str(&url)?
        .options([("search_path", config.schema.as_str())]);
    let store = PostgresStore::from_pool(
        sqlx::postgres::PgPoolOptions::new()
            .connect_with(options)
            .await?,
    );
    let (identity, created) = crate::ServerIdentity::load_or_create(&config.identity)?;
    anyhow::ensure!(
        !created,
        "candidate child must reuse the existing server identity"
    );
    store.bind_server_identity(&identity.server_id()).await?;
    let service = Service::with_policy(store, identity, 60, 900, JoinPolicy::Public)?;
    let mut tls =
        https_fixture_der(&service, config.certificate, config.key, &config.address).await?;
    std::fs::write(path.with_extension("ready"), std::process::id().to_string())?;
    (&mut tls.task).await??;
    anyhow::bail!("candidate child listener unexpectedly ended")
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn delegated_creation_uses_current_policy_and_initializes_restricted_boundary() -> Result<()>
{
    let (service, _directory) = fixture().await?;
    let (owner_id, owner_contact) = identity()?;
    let owner =
        grant_fixture_owner(&service, join(&service, &owner_id, owner_contact).await?).await?;
    let (delegate_id, delegate_contact) = identity()?;
    let delegate = join(&service, &delegate_id, delegate_contact).await?;
    activate_candidate(&service).await?;
    let role = Role {
        id: id(),
        name: "channel creator".into(),
        color: "#123456".into(),
        description: String::new(),
        priority: 10,
        permissions: [Permission::CreateChannels].into(),
        mentionable: false,
    };
    change(
        &service,
        &owner,
        request(0, RoleChange::PutRole { role: role.clone() }),
    )
    .await?;
    let creation = ChannelCreate {
        name: "delegated encrypted channel".into(),
        confidentiality_mode: ConfidentialityMode::Encrypted,
        idempotency_key: id(),
    };
    assert!(
        create_channel(
            State(service.clone()),
            headers(&delegate)?,
            Json(creation.clone())
        )
        .await
        .is_err()
    );
    change(
        &service,
        &owner,
        request(
            1,
            RoleChange::AssignRole {
                account_id: delegate.membership.value.account_id.clone(),
                role_id: role.id.clone(),
            },
        ),
    )
    .await?;
    let route = create_channel(
        State(service.clone()),
        headers(&delegate)?,
        Json(creation.clone()),
    )
    .await?
    .0;
    assert_eq!(
        create_channel(
            State(service.clone()),
            headers(&delegate)?,
            Json(creation.clone())
        )
        .await?
        .0,
        route
    );
    let restricted: bool = sqlx::query_scalar("SELECT account_restricted AND EXISTS(SELECT 1 FROM channel_account_access a WHERE a.channel_id=p.channel_id AND a.account_id=$2) FROM channel_access_policy p WHERE channel_id=$1")
        .bind(&route).bind(&delegate.membership.value.account_id).fetch_one(service.0.store.pool()).await?;
    assert!(restricted);
    assert!(
        channel(
            State(service.clone()),
            headers(&delegate)?,
            Path(route.clone()),
            Query(ChannelQuery { epoch: None })
        )
        .await
        .is_ok()
    );
    assert!(
        channel(
            State(service.clone()),
            headers(&owner)?,
            Path(route.clone()),
            Query(ChannelQuery { epoch: None })
        )
        .await
        .is_err()
    );
    change(
        &service,
        &owner,
        request(
            2,
            RoleChange::RevokeRole {
                account_id: delegate.membership.value.account_id.clone(),
                role_id: role.id,
            },
        ),
    )
    .await?;
    assert!(
        create_channel(State(service.clone()), headers(&delegate)?, Json(creation))
            .await
            .is_err()
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM channels")
        .fetch_one(service.0.store.pool())
        .await?;
    assert_eq!(count, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn role_workspace_actions_track_current_actor_target_and_counts() -> Result<()> {
    use cords_protocol::roles::{ADMIN_ROLE, DEFAULT_ROLE};
    let (service, _directory) = fixture().await?;
    let (owner_id, contact) = identity()?;
    let session = join(&service, &owner_id, contact).await?;
    let owner = grant_fixture_owner(&service, session).await?;
    let (delegate_id, contact) = identity()?;
    let delegate = join(&service, &delegate_id, contact).await?;
    let (target_id, contact) = identity()?;
    let target = join(&service, &target_id, contact).await?;
    activate_candidate(&service).await?;
    let (delegator, marker) = establish_delegation(&service, &owner, &delegate_id).await?;
    let key = encode(service.0.identity.signing_key.verifying_key().to_bytes());
    let signed = role_workspace::workspace(State(service.clone()), headers(&delegate)?)
        .await?
        .0;
    signed.verify(&key)?;
    let metadata = signed.value;
    assert_eq!(metadata.account_id, delegate.membership.value.account_id);
    assert_eq!(metadata.device_id, delegate.membership.value.device_id);
    assert_eq!(metadata.catalog.revision, 3);
    assert_eq!(metadata.counts[DEFAULT_ROLE], 3);
    assert_eq!(metadata.counts[&delegator.id], 1);
    assert!(metadata.editable.is_empty() && metadata.deletable.is_empty() && !metadata.can_create);
    let account = target_id.authorization.value.account_id.clone();
    let before = role_workspace::target(
        State(service.clone()),
        headers(&delegate)?,
        Path(account.clone()),
    )
    .await?
    .0;
    before.verify(&key)?;
    assert!(before.value.eligible);
    assert!(before.value.assignable.contains(&marker.id));
    assert!(!before.value.assignable.contains(ADMIN_ROLE));
    assert!(before.value.removable.is_empty());
    let available = role_workspace::members(
        State(service.clone()),
        headers(&delegate)?,
        Path(marker.id.clone()),
        Query(role_workspace::MemberPage {
            after: String::new(),
            assigned: false,
        }),
    )
    .await?
    .0;
    available.verify(&key)?;
    assert_eq!(available.value.member_count, 0);
    assert_eq!(available.value.members.len(), 3);
    for row in &available.value.members {
        assert_eq!(row.can_assign, row.account_id == account);
        assert!(!row.can_remove);
    }
    for protected in [
        &owner_id.authorization.value.account_id,
        &delegate_id.authorization.value.account_id,
    ] {
        let hints = role_workspace::target(
            State(service.clone()),
            headers(&delegate)?,
            Path(protected.clone()),
        )
        .await?
        .0
        .value;
        assert!(hints.assignable.is_empty() && hints.removable.is_empty());
    }
    change(
        &service,
        &delegate,
        request(
            3,
            RoleChange::AssignRole {
                account_id: account.clone(),
                role_id: marker.id.clone(),
            },
        ),
    )
    .await?;
    let after = role_workspace::target(
        State(service.clone()),
        headers(&delegate)?,
        Path(account.clone()),
    )
    .await?
    .0
    .value;
    assert_eq!(after.catalog.revision, 4);
    assert!(after.removable.contains(&marker.id) && !after.assignable.contains(&marker.id));
    let assigned = role_workspace::members(
        State(service.clone()),
        headers(&delegate)?,
        Path(marker.id.clone()),
        Query(role_workspace::MemberPage {
            after: String::new(),
            assigned: true,
        }),
    )
    .await?
    .0
    .value;
    assert_eq!(assigned.member_count, 1);
    assert_eq!(assigned.members.len(), 1);
    assert_eq!(assigned.members[0].account_id, account);
    assert!(assigned.members[0].can_remove && !assigned.members[0].can_assign);
    let ordinary_page = role_workspace::members(
        State(service.clone()),
        headers(&target)?,
        Path(marker.id.clone()),
        Query(role_workspace::MemberPage {
            after: String::new(),
            assigned: true,
        }),
    )
    .await?
    .0
    .value;
    assert!(
        ordinary_page
            .members
            .iter()
            .all(|row| !row.can_assign && !row.can_remove)
    );
    let own = role_workspace::workspace(State(service.clone()), headers(&owner)?)
        .await?
        .0
        .value;
    assert_eq!(own.counts[&marker.id], 1);
    assert!(
        own.editable.contains(&marker.id) && own.deletable.contains(&marker.id) && own.can_create
    );
    // An ordinary member receives the same current labels/counts, no authority.
    let ordinary = role_workspace::workspace(State(service.clone()), headers(&target)?)
        .await?
        .0
        .value;
    assert!(ordinary.editable.is_empty() && ordinary.deletable.is_empty() && !ordinary.can_create);
    change(
        &service,
        &owner,
        request(
            4,
            RoleChange::RevokeRole {
                account_id: delegate_id.authorization.value.account_id.clone(),
                role_id: delegator.id,
            },
        ),
    )
    .await?;
    let revoked = role_workspace::target(
        State(service.clone()),
        headers(&delegate)?,
        Path(account.clone()),
    )
    .await?
    .0
    .value;
    assert_eq!(revoked.catalog.revision, 5);
    assert!(revoked.assignable.is_empty() && revoked.removable.is_empty());
    // Invalidated device evidence cannot grant new authority. Existing admitted
    // account assignments nevertheless remain visible and removable by staff.
    sqlx::query("UPDATE device_contacts SET contact=jsonb_set(contact::jsonb,'{authorization,value,expires_at}',to_jsonb(1::BIGINT))::TEXT WHERE device_id=$1")
        .bind(&target.membership.value.device_id).execute(service.0.store.pool()).await?;
    let expired = role_workspace::members(
        State(service.clone()),
        headers(&owner)?,
        Path(marker.id.clone()),
        Query(role_workspace::MemberPage {
            after: String::new(),
            assigned: true,
        }),
    )
    .await?
    .0
    .value;
    assert_eq!(expired.member_count, 1);
    assert_eq!(expired.members.len(), 1);
    assert!(expired.members[0].can_remove && !expired.members[0].can_assign);
    sqlx::query("UPDATE memberships SET active=FALSE WHERE device_id=$1")
        .bind(&target.membership.value.device_id)
        .execute(service.0.store.pool())
        .await?;
    let departed = role_workspace::target(State(service.clone()), headers(&owner)?, Path(account))
        .await?
        .0
        .value;
    assert!(!departed.eligible && departed.assignable.is_empty());
    assert!(departed.removable.contains(&marker.id));
    let counts = role_workspace::workspace(State(service.clone()), headers(&owner)?)
        .await?
        .0
        .value
        .counts;
    assert_eq!(counts[DEFAULT_ROLE], 2);
    assert_eq!(counts[&marker.id], 0);
    let audit: i64 = sqlx::query_scalar("SELECT count(*) FROM role_policy_changes")
        .fetch_one(service.0.store.pool())
        .await?;
    assert_eq!(
        audit, 5,
        "presentation reads never write policy audit entries"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL"]
async fn role_member_pages_are_bounded_complete_and_default_is_implicit() -> Result<()> {
    use cords_protocol::roles::{DEFAULT_ROLE, ROLE_MEMBERS_PAGE_SIZE};
    let (service, _directory) = fixture().await?;
    let (owner_id, contact) = identity()?;
    let owner = grant_fixture_owner(&service, join(&service, &owner_id, contact).await?).await?;
    let mut expected = std::collections::BTreeSet::from([owner_id.authorization.value.account_id]);
    let mut last_device = String::new();
    for _ in 0..18 {
        let (identity, contact) = identity()?;
        expected.insert(identity.authorization.value.account_id.clone());
        last_device = identity.authorization.value.device_id.clone();
        join(&service, &identity, contact).await?;
    }
    activate_candidate(&service).await?;
    let key = encode(service.0.identity.signing_key.verifying_key().to_bytes());
    let mut after = String::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut sizes = Vec::new();
    loop {
        let signed = role_workspace::members(
            State(service.clone()),
            headers(&owner)?,
            Path(DEFAULT_ROLE.into()),
            Query(role_workspace::MemberPage {
                after: after.clone(),
                assigned: true,
            }),
        )
        .await?
        .0;
        signed.verify(&key)?;
        let page = signed.value;
        assert_eq!(page.after, after);
        assert_eq!(page.member_count, 19);
        assert!(page.members.len() <= ROLE_MEMBERS_PAGE_SIZE);
        sizes.push(page.members.len());
        for row in page.members {
            assert!(row.account_id > after && row.assigned && !row.can_assign && !row.can_remove);
            assert!(seen.insert(row.account_id));
        }
        match page.next_after {
            Some(next) => {
                assert!(next > after);
                after = next;
            }
            None => break,
        }
    }
    assert_eq!(sizes, [16, 3]);
    assert_eq!(seen, expected);
    let unassigned = role_workspace::members(
        State(service.clone()),
        headers(&owner)?,
        Path(DEFAULT_ROLE.into()),
        Query(role_workspace::MemberPage {
            after: String::new(),
            assigned: false,
        }),
    )
    .await?
    .0
    .value;
    assert!(unassigned.members.is_empty() && unassigned.next_after.is_none());
    assert_eq!(unassigned.member_count, 19);
    // Oversized per-account contact sets must fail before deserializing them.
    sqlx::query("UPDATE device_contacts SET contact=repeat('x',4194305) WHERE device_id=$1")
        .bind(&last_device)
        .execute(service.0.store.pool())
        .await?;
    let account: String =
        sqlx::query_scalar("SELECT account_id FROM device_contacts WHERE device_id=$1")
            .bind(last_device)
            .fetch_one(service.0.store.pool())
            .await?;
    let error = role_workspace::target(State(service.clone()), headers(&owner)?, Path(account))
        .await
        .err()
        .context("bounded contact refusal")?;
    assert_eq!(error.0, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error.1, "CORDS_ROLE_TARGET_DEVICE_LIMIT");
    Ok(())
}

/// The packaged member is the only process that opens the member vault after
/// ready. Drive the other two actors through authenticated client operations.
/// Each marker allows the operator to inspect the desktop before the next change.
#[tokio::test]
#[ignore = "manual packaged WSS policy transitions; requires a fresh fixture directory"]
async fn packaged_policy_fixture() -> Result<()> {
    use cords_client_core::accounts::AccountRegistry;
    use cords_protocol::roles::{ADMIN_ROLE, Override};
    let root = std::path::PathBuf::from(std::env::var("CORDS_PACKAGED_POLICY_FIXTURE")?);
    anyhow::ensure!(
        root.is_absolute() && !root.exists(),
        "expected new fixture directory"
    );
    std::fs::create_dir(&root)?;
    let (service, _directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let ca = root.join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let registry = AccountRegistry::open(&root.join("member"), &migrations, Some(&ca)).await?;
    let actors = AccountRegistry::open(&root.join("actors"), &migrations, Some(&ca)).await?;
    let password = "Local packaged policy fixture only 2786!";
    let mut owner = actors.create("Policy owner", password, false).await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    let mut admin = actors
        .create("Policy administrator", password, false)
        .await?;
    admin.trust(&tls.origin).await?;
    admin.authenticate().await?;
    let mut member = registry.create("Policy member", password, false).await?;
    member.trust(&tls.origin).await?;
    member.authenticate().await?;
    let account = member.status().account_id;
    let device = member.status().device_id;
    owner
        .change_role_policy(&request(
            0,
            RoleChange::AssignRole {
                account_id: admin.status().account_id,
                role_id: ADMIN_ROLE.into(),
            },
        ))
        .await?;
    let role = Role {
        id: id(),
        name: "Reviewers".into(),
        color: "#88bbcc".into(),
        description: String::new(),
        priority: 20,
        permissions: Default::default(),
        mentionable: false,
    };
    owner
        .change_role_policy(&request(1, RoleChange::PutRole { role: role.clone() }))
        .await?;
    owner
        .change_role_policy(&request(
            2,
            RoleChange::AssignRole {
                account_id: account.clone(),
                role_id: role.id.clone(),
            },
        ))
        .await?;
    assert!(
        member
            .create_channel("ordinary member cannot create")
            .await
            .is_err()
    );
    let public = admin
        .create_channel_with_mode("Review public", ConfidentialityMode::Public)
        .await?;
    let secure = owner.create_channel("Review encrypted").await?;
    member.publish_key_package().await?;
    owner.add_member(&secure, &device).await?;
    member.join_channel(&secure).await?;
    member.publish_key_package().await?;
    admin.send(&public, "Administrator public baseline").await?;
    owner.send(&secure, "Owner encrypted baseline").await?;
    member.synchronize().await?;
    member.shutdown().await;
    let wait = |name: &'static str| {
        let marker = root.join(name);
        async move {
            println!("Waiting for {name}");
            tokio::time::timeout(Duration::from_mins(12), async {
                while !marker.exists() {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            })
            .await
        }
    };
    std::fs::write(root.join("ready"), &account)?;
    let rule = |route: &str, allow: Option<Permission>, deny: Option<Permission>| {
        RoleChange::SetChannelOverride {
            channel_id: route.into(),
            role_id: role.id.clone(),
            rule: Override {
                allow: allow.into_iter().collect(),
                deny: deny.into_iter().collect(),
            },
        }
    };
    wait("deny-send").await?;
    owner
        .change_role_policy(&request(
            3,
            rule(&public, None, Some(Permission::SendMessages)),
        ))
        .await?;
    wait("allow-send").await?;
    owner
        .change_role_policy(&request(
            4,
            rule(&public, Some(Permission::SendMessages), None),
        ))
        .await?;
    wait("deny-read").await?;
    owner
        .change_role_policy(&request(
            5,
            rule(&public, None, Some(Permission::ReadMessages)),
        ))
        .await?;
    owner
        .change_role_policy(&request(
            6,
            rule(&secure, None, Some(Permission::ReadMessages)),
        ))
        .await?;
    owner.synchronize().await?;
    assert!(owner.pending_removals(&secure).await?.is_empty());
    owner.send(&secure, "Excluded epoch marker").await?;
    wait("inherit").await?;
    owner
        .change_role_policy(&request(7, rule(&public, None, None)))
        .await?;
    owner
        .change_role_policy(&request(8, rule(&secure, None, None)))
        .await?;
    admin
        .send(&public, "Administrator restored public access")
        .await?;
    wait("enroll").await?;
    owner.add_member(&secure, &device).await?;
    owner.send(&secure, "Fresh welcome marker").await?;
    owner
        .change_role_policy(&request(
            9,
            RoleChange::RevokeRole {
                account_id: account.clone(),
                role_id: role.id,
            },
        ))
        .await?;
    wait("stop").await?;
    for (actor, route, body) in [
        (&mut admin, public, "Public receipt"),
        (&mut owner, secure, "Encrypted receipt"),
    ] {
        actor.sync_route(&route).await?;
        let messages = actor.history(&route).await?;
        anyhow::ensure!(
            messages
                .iter()
                .filter(|message| message.sender_account_id == account && message.body == body)
                .count()
                == 1,
            "expected exactly one packaged {body}"
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "manual real Qt role acceptance; requires explicit fixture directory and stop file"]
async fn native_role_management_fixture() -> Result<()> {
    use cords_client_core::accounts::AccountRegistry;
    let root = std::path::PathBuf::from(std::env::var("CORDS_NATIVE_ROLE_FIXTURE")?);
    anyhow::ensure!(
        root.is_absolute() && !root.exists(),
        "fixture must be new and absolute"
    );
    std::fs::create_dir(&root)?;
    let (service, _directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let ca = root.join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let migrations =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
    let owner_registry = AccountRegistry::open(&root.join("owner"), &migrations, Some(&ca)).await?;
    let member_registry =
        AccountRegistry::open(&root.join("member"), &migrations, Some(&ca)).await?;
    let other_registry = AccountRegistry::open(&root.join("other"), &migrations, Some(&ca)).await?;
    let password = "Native role fixture only 9841!";
    let mut owner = owner_registry.create("Role owner", password, false).await?;
    let mut member = member_registry
        .create("Role member", password, false)
        .await?;
    let mut other = other_registry
        .create("Other role member", password, false)
        .await?;
    owner.trust(&tls.origin).await?;
    owner.claim_ownership(&code).await?;
    member.trust(&tls.origin).await?;
    member.authenticate().await?;
    other.trust(&tls.origin).await?;
    other.authenticate().await?;
    let role = Role {
        id: id(),
        name: "Live native guides".into(),
        color: "#88bbcc".into(),
        description: String::new(),
        priority: 20,
        permissions: Default::default(),
        mentionable: false,
    };
    owner
        .change_role_policy(&request(0, RoleChange::PutRole { role: role.clone() }))
        .await?;
    let owner_account = owner.status().account_id;
    let member_account = member.status().account_id;
    let other_account = other.status().account_id;
    owner.shutdown().await;
    member.shutdown().await;
    other.shutdown().await;
    std::fs::write(
        root.join("ready.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "fixture":"native-roles-v1", "owner_state":root.join("owner"), "member_state":root.join("member"),
            "owner_account":owner_account,"member_account":member_account,"other_account":other_account,"ca":ca,"role":role.id
        }))?,
    )?;
    println!("Native role fixture ready at {}", root.display());
    tokio::time::timeout(Duration::from_mins(15), async {
        while !root.join("stop").exists() {
            anyhow::ensure!(!tls.task.is_finished(), "role fixture TLS listener stopped");
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("native role fixture timed out")??;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM account_roles WHERE role_id=$1")
        .bind(&role.id)
        .fetch_one(service.0.store.pool())
        .await?;
    anyhow::ensure!(count == 0, "native profile removal was not durable");
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM role_policy_changes WHERE operation IN ('assign_role','revoke_role')",
    )
    .fetch_one(service.0.store.pool())
    .await?;
    anyhow::ensure!(
        audits == 4,
        "expected two native assignments and two removals, got {audits}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and real native workers over TLS"]
async fn native_role_target_controls_use_fresh_enforced_admission_and_live_metadata() -> Result<()>
{
    let (service, _directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let root = tempfile::tempdir()?;
    let ca = root.path().join("ca.pem");
    std::fs::write(&ca, certificate.cert.pem())?;
    let origin = tls.origin.clone();
    let role_id = id();
    let expected_role = role_id.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        use cords_qt_bridge::{Desktop, ffi, start_desktop};
        fn wait(desktop: &Desktop, completed: u64, allow_error: bool) -> Result<ffi::Snapshot> {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
            while std::time::Instant::now() < deadline {
                for snapshot in desktop.take_updates()? {
                    if snapshot.completed >= completed {
                        anyhow::ensure!(
                            allow_error || snapshot.error.is_empty(),
                            "native operation {completed}: {}",
                            snapshot.error
                        );
                        return Ok(snapshot);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            anyhow::bail!("native role operation {completed} timed out")
        }
        let migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite");
        let open = |name: &str| {
            start_desktop(
                root.path().join(name).to_string_lossy().into(),
                migrations.to_string_lossy().into(),
                ca.to_string_lossy().into(),
            )
        };
        let owner = open("owner")?;
        let member = open("member")?;
        wait(&owner, 0, false)?;
        wait(&member, 0, false)?;
        let password = "Native role network acceptance 5932!";
        owner.create_account("Owner".into(), password.into(), false)?;
        wait(&owner, 1, false)?;
        member.create_account("Member".into(), password.into(), false)?;
        let account = wait(&member, 1, false)?.account;
        owner.trust_server(origin.clone())?;
        wait(&owner, 2, false)?;
        owner.claim_ownership(code.to_string())?;
        wait(&owner, 3, false)?;
        member.trust_server(origin)?;
        wait(&member, 2, false)?;
        member.authenticate()?;
        assert_eq!(wait(&member, 3, false)?.admission, "active");
        owner.load_roles()?;
        let catalog = wait(&owner, 4, false)?;
        assert!(catalog.roles_active && catalog.can_create_roles);
        let role = || ffi::RoleRow {
            editable: false,
            deletable: false,
            member_count: 0,
            id: role_id.clone(),
            name: "Native guides".into(),
            color: "#88bbcc".into(),
            description: String::new(),
            priority: 20,
            permissions: vec![],
            mentionable: false,
        };
        owner.put_role(role(), catalog.revision, id())?;
        let created = wait(&owner, 5, false)?;
        assert_eq!(created.revision, 1);
        owner.load_account_roles(account.clone())?;
        let target = wait(&owner, 6, false)?.role_target;
        assert!(target.loaded && target.assignable.contains(&role_id));
        owner.assign_role(
            account.clone(),
            role_id.clone(),
            false,
            target.revision,
            id(),
        )?;
        let assigned = wait(&owner, 7, false)?;
        assert!(assigned.role_target.assigned.contains(&role_id));
        assert!(assigned.role_target.removable.contains(&role_id));
        assert_eq!(
            assigned
                .roles
                .iter()
                .find(|row| row.id == role_id)
                .context("counted role")?
                .member_count,
            1
        );
        member.load_account_roles(account.clone())?;
        let read_only = wait(&member, 4, false)?.role_target;
        assert!(read_only.assigned.contains(&role_id));
        assert!(read_only.assignable.is_empty() && read_only.removable.is_empty());
        owner.load_profile(account.clone())?;
        let profile = wait(&owner, 8, false)?;
        assert_eq!(profile.profile.account, account);
        assert_eq!(profile.role_target.account, account);
        owner.assign_role(
            account.clone(),
            role_id.clone(),
            true,
            profile.revision,
            id(),
        )?;
        let removed = wait(&owner, 9, false)?;
        assert!(removed.role_target.assigned.is_empty());
        assert_eq!(
            removed
                .roles
                .iter()
                .find(|row| row.id == role_id)
                .context("removed role count")?
                .member_count,
            0
        );
        member.load_roles()?;
        wait(&member, 5, false)?;
        let mut renamed = role();
        renamed.name = "Live updated guides".into();
        owner.put_role(renamed, removed.revision, id())?;
        wait(&owner, 10, false)?;
        // No explicit member refresh: the existing unlocked worker must observe
        // external catalog changes and target actions within its refresh bound.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        let mut observed = false;
        while std::time::Instant::now() < deadline && !observed {
            for snapshot in member.take_updates()? {
                observed |= snapshot
                    .roles
                    .iter()
                    .any(|row| row.id == role_id && row.name == "Live updated guides")
                    && snapshot.role_target.loaded
                    && snapshot.role_target.assigned.is_empty();
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        anyhow::ensure!(
            observed,
            "member did not receive live role metadata without reopening profile"
        );
        owner.load_role_members(role_id.clone(), false, String::new())?;
        let available = wait(&owner, 11, false)?.role_members;
        assert!(available.loaded && !available.assigned && available.next_after.is_empty());
        assert_eq!(available.role, role_id);
        assert_eq!(available.member_count, 0);
        assert_eq!(available.rows.len(), 2);
        for row in &available.rows {
            assert_eq!(row.can_assign, row.account == account);
            assert!(!row.can_remove);
        }
        owner.load_role_members(role_id.clone(), true, String::new())?;
        let assigned = wait(&owner, 12, false)?.role_members;
        assert!(assigned.loaded && assigned.assigned && assigned.rows.is_empty());
        owner.load_role_members(
            cords_protocol::roles::DEFAULT_ROLE.into(),
            true,
            String::new(),
        )?;
        let default = wait(&owner, 13, false)?.role_members;
        assert_eq!(default.member_count, 2);
        assert!(
            default
                .rows
                .iter()
                .all(|row| !row.can_assign && !row.can_remove)
        );
        member.assign_role(account, role_id, false, 4, id())?;
        let denied = wait(&member, 6, true)?.error;
        assert!(
            !denied.is_empty(),
            "ordinary account must not grant itself a role"
        );
        owner.lock_account(false)?;
        let owner_locked = wait(&owner, 14, false)?;
        assert!(!owner_locked.role_members.loaded && owner_locked.role_members.rows.is_empty());
        member.lock_account(false)?;
        let locked = wait(&member, 7, true)?;
        assert!(!locked.unlocked && !locked.role_target.loaded);
        assert!(
            locked.error.is_empty() || locked.error == denied,
            "locking returned a new unexpected failure: {}",
            locked.error
        );
        Ok(())
    })
    .await??;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM account_roles WHERE role_id=$1")
        .bind(expected_role)
        .fetch_one(service.0.store.pool())
        .await?;
    assert_eq!(count, 0);
    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM role_policy_changes")
        .fetch_one(service.0.store.pool())
        .await?;
    assert_eq!(audits, 4);
    Ok(())
}

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and TLS"]
async fn activity_sibling_sessions_and_channel_denials() -> Result<()> {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_rustls::{TlsConnector, rustls};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest as _};

    let (service, _directory, code) = fixture_with_state(false).await?;
    activate_candidate(&service).await?;
    let (owner_id, owner_contact) = identity()?;
    let owner = claim_ownership(
        State(service.clone()),
        Json(ownership_request(&service, &owner_id, owner_contact, &code).await?),
    )
    .await?
    .0;
    let (member_id, member_contact) = identity()?;
    let member = join(&service, &member_id, member_contact).await?;

    use cords_protocol::activity::{PROTOCOL, Pulse, Reply};
    let route = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            confidentiality_mode: ConfidentialityMode::Public,
            name: "Public".into(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    let private = create_channel(
        State(service.clone()),
        headers(&owner)?,
        Json(ChannelCreate {
            confidentiality_mode: ConfidentialityMode::Encrypted,
            name: "Private".into(),
            idempotency_key: id(),
        }),
    )
    .await?
    .0;
    let key = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
    let mut authorization = member_id.authorization.value.clone();
    authorization.device_id = id();
    authorization.device_public_key = encode(key.verifying_key().to_bytes());
    authorization.generation += 1;
    authorization.previous_record_hash = Some(hash(canonical(&member_id.authorization)?));
    let authorization = member_id.sign_root(authorization)?;
    let crypto = ConversationCrypto::new(authorization.value.device_id.clone())?;
    let sibling = Contact {
        mls_binding: cords_identity::sign(
            &key,
            cords_protocol::messaging::MlsBinding {
                version: 1,
                account_id: authorization.value.account_id.clone(),
                device_id: authorization.value.device_id.clone(),
                authorization_hash: hash(canonical(&authorization)?),
                mls_public_key: encode(crypto.public_key()),
            },
        )?,
        authorization,
        user_card: None,
    };

    let second = sibling_session(&service, &sibling, &key).await?;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let tls = https_fixture(&service, &certificate).await?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(certificate.cert.der().clone())?;
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let config = Arc::new(config);
    let connect = |token: String| {
        let config = config.clone();
        let tls = &tls;
        async move {
            let stream = tokio::net::TcpStream::connect(
                tls.origin.strip_prefix("https://").context("TLS origin")?,
            )
            .await?;
            let stream = TlsConnector::from(config.clone())
                .connect(
                    rustls::pki_types::ServerName::try_from("localhost")?,
                    stream,
                )
                .await?;
            let mut request = format!(
                "{}/api/v1/events",
                tls.origin.replacen("https://", "wss://", 1)
            )
            .into_client_request()?;
            request
                .headers_mut()
                .insert("authorization", format!("Bearer {}", token).parse()?);
            request
                .headers_mut()
                .insert("sec-websocket-protocol", PROTOCOL.parse()?);
            Ok::<_, anyhow::Error>(tokio_tungstenite::client_async(request, stream).await?.0)
        }
    };

    async fn exchange(
        socket: &mut tokio_tungstenite::WebSocketStream<
            tokio_rustls::client::TlsStream<tokio::net::TcpStream>,
        >,
        serial: u64,
        route: &str,
    ) -> Result<Option<Vec<cords_protocol::activity::Entry>>> {
        let pulse = Pulse {
            serial,
            available: true,
            route: route.to_owned(),
            remaining_ms: if route.is_empty() { 0 } else { 6000 },
        };
        socket.send(Message::Binary(pulse.encode().into())).await?;
        let Some(Ok(Message::Binary(bytes))) =
            tokio::time::timeout(Duration::from_secs(4), socket.next()).await?
        else {
            return Ok(None);
        };
        Ok(Some(
            Reply::decode(&bytes, serial)
                .context("invalid reply")?
                .entries
                .unwrap_or_default(),
        ))
    }
    let mut tx = service.0.store.pool().begin().await?;
    service
        .require_current_policy(
            &mut tx,
            &member.membership.value,
            Permission::SendMessages,
            Some(&route),
        )
        .await?;
    tx.commit().await?;
    // Start the clients together. A raw test socket has no background
    // heartbeat while the test waits for another TLS handshake.
    let (mut first, mut other, mut reader) = tokio::try_join!(
        connect(member.token.clone()), connect(second.token.clone()), connect(owner.token.clone())
    )?;
    let (a,b) = tokio::try_join!(exchange(&mut first, 1, &route), exchange(&mut other, 1, ""))?;
    assert!(a.is_some() && b.is_some());
    let rows = exchange(&mut reader, 1, "")
        .await?
        .context("missing observer snapshot")?;
    assert_eq!(
        rows.iter()
            .filter(|e| e.account == member.membership.value.account_id && e.online_ms > 0)
            .count(),
        1
    );
    assert!(rows.iter().any(|e| e.route == route));
    drop(first);
    tokio::time::sleep(Duration::from_millis(750)).await;
    let rows = exchange(&mut reader, 2, "")
        .await?
        .context("missing observer snapshot")?;
    assert_eq!(rows.iter().filter(|e| e.online_ms > 0).count(), 1);
    assert!(rows.iter().all(|e| e.route.is_empty()));
    drop(other);
    drop(reader);
    let mut no_mls = connect(second.token.clone()).await?;
    assert!(exchange(&mut no_mls, 1, &private).await?.is_none());
    deny_channel(&service, &route, Permission::SendMessages).await?;
    let mut denied = connect(member.token.clone()).await?;
    assert!(exchange(&mut denied, 1, &route).await?.is_none());
    deny_channel(&service, &route, Permission::ReadMessages).await?;
    let (mut denied_reader, mut holder) = tokio::try_join!(
        connect(member.token.clone()), connect(owner.token.clone())
    )?;
    assert!(exchange(&mut holder, 1, &route).await?.is_some());
    let rows = exchange(&mut denied_reader, 1, "")
        .await?
        .context("no member snapshot")?;
    assert!(rows.iter().any(|e| e.online_ms > 0));
    assert!(rows.iter().all(|e| e.route.is_empty()));
    // Stopping a restricted typing signal must look like an idle reply
    // to the denied reader, even while availability remains visible.
    tokio::time::sleep(Duration::from_millis(750)).await;
    assert!(exchange(&mut holder, 2, "").await?.is_some());
    let pulse = Pulse { serial: 2, available: true, ..Pulse::default() };
    denied_reader.send(Message::Binary(pulse.encode().into())).await?;
    let Some(Ok(Message::Binary(bytes))) =
        tokio::time::timeout(Duration::from_secs(4), denied_reader.next()).await?
    else {
        anyhow::bail!("missing idle reply");
    };
    assert!(Reply::decode(&bytes, 2).context("invalid idle reply")?.entries.is_none());
    Ok(())
}
