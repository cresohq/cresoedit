use std::error::Error;

use serde_json::json;

use super::{ResetCreditStatus, ResetCredits, ResetOutcome};

const NOW: u64 = 1_800_000_000;

#[test]
fn reads_details_and_counts_only_available_unexpired_credits() -> Result<(), Box<dyn Error>> {
    let credits = ResetCredits::parse(&json!({
        "rateLimits": {},
        "rateLimitResetCredits": {
            "availableCount": 4,
            "credits": [
                {
                    "id": "late", "title": "Referral", "grantedAt": 1_790_000_000,
                    "expiresAt": NOW + 9_000, "resetType": "codexRateLimits", "status": "available"
                },
                {
                    "id": "early", "title": " Gift ", "description": "Thanks!",
                    "grantedAt": "2026-12-01T10:00:00Z", "expiresAt": NOW + 60,
                    "status": "available"
                },
                { "id": "forever", "grantedAt": 1_790_000_000, "status": "available" },
                { "id": "gone", "expiresAt": NOW - 1, "status": "available" },
                { "id": "used", "status": "redeemed" },
                { "id": "busy", "status": "redeeming" },
                { "id": "odd", "status": "somethingNew", "resetType": "unknown" },
                { "title": "no id" }
            ]
        }
    }));
    let credits = credits.ok_or("summary expected")?;
    assert_eq!(credits.available_count, 4);
    assert_eq!(credits.credits.as_ref().map(Vec::len), Some(7));
    let usable: Vec<&str> = credits.usable(NOW).iter().map(|c| c.id.as_str()).collect();
    assert_eq!(usable, ["early", "late", "forever"]);
    assert_eq!(credits.available(NOW), 3);
    let next = credits.next_credit(NOW);
    assert_eq!(next.map(|c| c.title.as_deref()), Some(Some("Gift")));
    assert_eq!(next.and_then(|c| c.description.as_deref()), Some("Thanks!"));
    assert_eq!(next.and_then(|c| c.granted_at), Some(1_796_119_200));
    let statuses: Vec<ResetCreditStatus> = credits
        .credits
        .iter()
        .flatten()
        .skip(4)
        .map(|c| c.status)
        .collect();
    assert_eq!(
        statuses,
        [
            ResetCreditStatus::Redeemed,
            ResetCreditStatus::Redeeming,
            ResetCreditStatus::Unknown
        ]
    );
    Ok(())
}

#[test]
fn null_details_fall_back_to_the_reported_count() {
    let credits = ResetCredits::parse(&json!({
        "rateLimitResetCredits": { "availableCount": 2, "credits": null }
    }));
    assert_eq!(
        credits,
        Some(ResetCredits {
            available_count: 2,
            credits: None
        })
    );
    assert_eq!(credits.map(|c| c.available(NOW)), Some(2));
}

#[test]
fn empty_lists_and_missing_summaries() {
    let empty = ResetCredits::parse(&json!({
        "rateLimitResetCredits": { "availableCount": 0, "credits": [] }
    }));
    assert_eq!(empty.as_ref().map(|c| c.available(NOW)), Some(0));
    assert_eq!(empty.and_then(|c| c.next_credit(NOW).cloned()), None);
    // Details win over a stale count: every listed credit expired.
    let expired = ResetCredits::parse(&json!({
        "rate_limit_reset_credits": {
            "available_count": 1,
            "credits": [{ "id": "a", "expires_at": NOW, "status": "available" }]
        }
    }));
    assert_eq!(expired.map(|c| c.available(NOW)), Some(0));
    assert_eq!(ResetCredits::parse(&json!({ "rateLimits": {} })), None);
    assert_eq!(
        ResetCredits::parse(&json!({ "rateLimitResetCredits": null })),
        None
    );
}

#[test]
fn consume_outcomes() {
    let outcome = |raw: &str| ResetOutcome::parse(&json!({ "outcome": raw }));
    assert_eq!(outcome("reset"), ResetOutcome::Reset);
    assert_eq!(outcome("nothingToReset"), ResetOutcome::NothingToReset);
    assert_eq!(outcome("noCredit"), ResetOutcome::NoCredit);
    assert_eq!(outcome("alreadyRedeemed"), ResetOutcome::AlreadyRedeemed);
    assert_eq!(
        outcome("later"),
        ResetOutcome::Unknown(String::from("later"))
    );
    assert_eq!(
        ResetOutcome::parse(&json!({})),
        ResetOutcome::Unknown(String::new())
    );
}
