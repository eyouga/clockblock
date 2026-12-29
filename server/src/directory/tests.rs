use std::sync::Arc;

use clockblock_model::time::{Clock, FakeClock};

use super::*;
use crate::auth::{AuthError, authenticate_device};
use crate::db::Pool;
use crate::testing;

async fn setup() -> (Pool, Arc<FakeClock>) {
    (testing::database().await, testing::clock())
}

fn now(clock: &FakeClock) -> UnixMillis {
    clock.now().wall
}

fn mac(code: &str) -> EnrollRequest {
    EnrollRequest {
        code: code.to_owned(),
        name: "biggie".into(),
        platform: "macos".into(),
        ..EnrollRequest::default()
    }
}

async fn user_and_code(db: &mut Client, clock: &FakeClock) -> (User, IssuedCode) {
    let user = create_user(db, now(clock), Actor::Operator, "Lucien")
        .await
        .unwrap();
    let code = issue_code(db, now(clock), Actor::Operator, user.id, DEFAULT_CODE_TTL)
        .await
        .unwrap();
    (user, code)
}

#[test]
fn codes_read_forgivingly() {
    for _ in 0..200 {
        let c = new_code();
        assert_eq!(normalize_code(&c).as_deref(), Some(c.as_str()));
        let typed = display_code(&c).to_lowercase();
        assert_eq!(normalize_code(&typed).as_deref(), Some(c.as_str()));
    }
    assert_eq!(normalize_code("o1il-0000").as_deref(), Some("01110000"));
    assert_eq!(normalize_code(" abcd efgh ").as_deref(), Some("ABCDEFGH"));
    assert_eq!(normalize_code("ABCD-EFG"), None);
    assert_eq!(normalize_code("ABCD-EFGHJ"), None);
    assert_eq!(normalize_code("ABCD-EFGU"), None);
    assert_eq!(normalize_code("ABCD-EFGÉ"), None);
}

#[tokio::test]
async fn users_are_found_by_id_or_unique_name() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let lucien = create_user(db, now(&clock), Actor::Operator, "  Lucien ")
        .await
        .unwrap();
    assert_eq!(lucien.display_name, "Lucien");
    assert!(!lucien.is_minor && !lucien.has_login);
    assert_eq!(find_user(&*db, "lucien").await.unwrap(), lucien);
    assert_eq!(
        find_user(&*db, &lucien.id.0.to_string()).await.unwrap(),
        lucien
    );

    create_user(db, now(&clock), Actor::Operator, "LUCIEN")
        .await
        .unwrap();
    assert!(matches!(
        find_user(&*db, "Lucien").await,
        Err(DirectoryError::Ambiguous(_))
    ));
    assert!(matches!(
        find_user(&*db, "nobody").await,
        Err(DirectoryError::NotFound(_))
    ));
    assert!(matches!(
        create_user(db, now(&clock), Actor::Operator, " ").await,
        Err(DirectoryError::Invalid(_))
    ));
    assert_eq!(users(&*db).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_code_enrolls_one_device_once() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let (user, code) = user_and_code(db, &clock).await;
    assert_eq!(code.expires_at.0 - now(&clock).0, 15 * 60 * 1000);

    let enrolled = enroll(db, now(&clock), &mac(&code.code)).await.unwrap();
    assert_eq!(enrolled.user, user.id);
    let auth = authenticate_device(&*db, now(&clock), &enrolled.token)
        .await
        .unwrap();
    assert_eq!((auth.device, auth.user), (enrolled.device, user.id));

    let listed = devices(&*db, Some(user.id)).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (
            listed[0].name.as_str(),
            listed[0].platform.as_str(),
            listed[0].status.as_str()
        ),
        ("biggie", "macos", "active")
    );
    assert_eq!(listed[0].last_seen_at, Some(now(&clock)));

    assert!(matches!(
        enroll(db, now(&clock), &mac(&code.code)).await,
        Err(EnrollError::InvalidCode)
    ));

    let log = audit::latest(&*db, 10).await.unwrap();
    let actions: Vec<&str> = log.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(
        actions,
        ["device.enroll", "enrollment_code.issue", "user.create"]
    );
    let raw = normalize_code(&code.code).unwrap();
    for e in &log {
        let details = e.details.to_string();
        assert!(!details.contains(&raw) && !details.contains(&enrolled.token));
    }
}

#[tokio::test]
async fn codes_expire() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let user = create_user(db, now(&clock), Actor::Operator, "Lucien")
        .await
        .unwrap();
    let ttl = Duration::from_secs(5 * 60);
    let late = issue_code(db, now(&clock), Actor::Operator, user.id, ttl)
        .await
        .unwrap();
    clock.advance(ttl);
    assert!(matches!(
        enroll(db, now(&clock), &mac(&late.code)).await,
        Err(EnrollError::InvalidCode)
    ));
    let in_time = issue_code(db, now(&clock), Actor::Operator, user.id, ttl)
        .await
        .unwrap();
    clock.advance(ttl - Duration::from_secs(1));
    enroll(db, now(&clock), &mac(&in_time.code)).await.unwrap();
}

#[tokio::test]
async fn code_lifetimes_and_users_are_checked() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let user = create_user(db, now(&clock), Actor::Operator, "Lucien")
        .await
        .unwrap();
    for ttl in [Duration::from_secs(30), Duration::from_secs(25 * 3600)] {
        assert!(matches!(
            issue_code(db, now(&clock), Actor::Operator, user.id, ttl).await,
            Err(DirectoryError::Invalid(_))
        ));
    }
    assert!(matches!(
        issue_code(
            db,
            now(&clock),
            Actor::Operator,
            UserId::random(),
            DEFAULT_CODE_TTL
        )
        .await,
        Err(DirectoryError::NotFound(_))
    ));
}

#[tokio::test]
async fn bad_requests_leave_the_code_unused() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let (_, code) = user_and_code(db, &clock).await;
    let bad = [
        EnrollRequest {
            platform: "amiga".into(),
            ..mac(&code.code)
        },
        EnrollRequest {
            name: "  ".into(),
            ..mac(&code.code)
        },
        EnrollRequest {
            name: "x".repeat(101),
            ..mac(&code.code)
        },
        EnrollRequest {
            capabilities: Some(json!([1])),
            ..mac(&code.code)
        },
    ];
    for req in &bad {
        assert!(
            matches!(
                enroll(db, now(&clock), req).await,
                Err(EnrollError::Invalid(_))
            ),
            "{req:?}"
        );
    }
    let typed = code.code.to_lowercase().replace('-', " ");
    enroll(db, now(&clock), &mac(&typed)).await.unwrap();
}

#[tokio::test]
async fn racing_devices_get_one_enrollment() {
    let (pool, clock) = setup().await;
    let code = {
        let mut conn = pool.get().await.unwrap();
        let db: &mut Client = &mut conn;
        user_and_code(db, &clock).await.1
    };
    let (mut a, mut b) = (pool.get().await.unwrap(), pool.get().await.unwrap());
    let at = now(&clock);
    let (req_a, req_b) = (mac(&code.code), mac(&code.code));
    let (ra, rb) = tokio::join!(enroll(&mut a, at, &req_a), enroll(&mut b, at, &req_b));
    let wins = [ra.is_ok(), rb.is_ok()];
    assert_eq!(wins.iter().filter(|w| **w).count(), 1, "{ra:?} {rb:?}");
    assert_eq!(devices(&**a, None).await.unwrap().len(), 1);
}

#[tokio::test]
async fn revoking_ends_the_token() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let (_, code) = user_and_code(db, &clock).await;
    let enrolled = enroll(db, now(&clock), &mac(&code.code)).await.unwrap();

    assert!(
        revoke_device(db, now(&clock), Actor::Operator, enrolled.device)
            .await
            .unwrap()
    );
    assert!(matches!(
        authenticate_device(&*db, now(&clock), &enrolled.token).await,
        Err(AuthError::Revoked)
    ));
    assert_eq!(
        device(&*db, enrolled.device).await.unwrap().status,
        "revoked"
    );
    assert!(
        !revoke_device(db, now(&clock), Actor::Operator, enrolled.device)
            .await
            .unwrap()
    );
    assert!(matches!(
        revoke_device(db, now(&clock), Actor::Operator, DeviceId::random()).await,
        Err(DirectoryError::NotFound(_))
    ));
    assert!(matches!(
        authenticate_device(&*db, now(&clock), "cbd_nope").await,
        Err(AuthError::Unknown)
    ));
}

#[tokio::test]
async fn inactive_accounts_neither_enroll_nor_sync() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let (user, code) = user_and_code(db, &clock).await;
    let enrolled = enroll(db, now(&clock), &mac(&code.code)).await.unwrap();
    let second = issue_code(db, now(&clock), Actor::Operator, user.id, DEFAULT_CODE_TTL)
        .await
        .unwrap();
    db.execute(
        "UPDATE users SET status = 'suspended' WHERE id = $1",
        &[&user.id.0],
    )
    .await
    .unwrap();
    assert!(matches!(
        enroll(db, now(&clock), &mac(&second.code)).await,
        Err(EnrollError::InvalidCode)
    ));
    assert!(matches!(
        authenticate_device(&*db, now(&clock), &enrolled.token).await,
        Err(AuthError::UserInactive)
    ));
    assert!(matches!(
        issue_code(db, now(&clock), Actor::Operator, user.id, DEFAULT_CODE_TTL).await,
        Err(DirectoryError::Invalid(_))
    ));
}

#[tokio::test]
async fn last_use_is_noted_once_a_minute() {
    let (pool, clock) = setup().await;
    let mut conn = pool.get().await.unwrap();
    let db: &mut Client = &mut conn;
    let (_, code) = user_and_code(db, &clock).await;
    let start = now(&clock);
    let enrolled = enroll(db, start, &mac(&code.code)).await.unwrap();
    clock.advance(Duration::from_secs(30));
    authenticate_device(&*db, now(&clock), &enrolled.token)
        .await
        .unwrap();
    let seen = device(&*db, enrolled.device).await.unwrap().last_seen_at;
    assert_eq!(seen, Some(start));

    clock.advance(Duration::from_secs(31));
    authenticate_device(&*db, now(&clock), &enrolled.token)
        .await
        .unwrap();
    let seen = device(&*db, enrolled.device).await.unwrap().last_seen_at;
    assert_eq!(seen, Some(now(&clock)));
}
