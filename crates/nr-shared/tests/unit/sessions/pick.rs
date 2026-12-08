use super::sample::{seed, session};
use super::*;
use crate::model::made_up_kinds::{heavy_a, heavy_b, light_a};

fn pooled(sessions: &[&PooledSession]) -> Vec<Arc<PooledSession>> {
    sessions.iter().map(|s| Arc::new((*s).clone())).collect()
}

fn keys(sessions: &[Arc<PooledSession>]) -> Vec<&str> {
    sessions.iter().map(|s| s.storage_key()).collect()
}

fn ask<'a>(seeds: &'a [ProxyCandidate], country: &'a str, now_ms: u64) -> Ask<'a> {
    Ask {
        country: Country::parse(country).unwrap(),
        seeds,
        exits: Exits::Any,
        now_ms,
    }
}

#[test]
fn several_sessions_of_a_site_are_lent_each_through_its_own_exit() {
    let seeds = [
        seed("isp-1", ProxyKind::Isp, None),
        seed("isp-2", ProxyKind::Isp, None),
    ];
    let (a, b) = (session("a", &seeds[0], 1), session("b", &seeds[1], 1));
    let picked = standing(pooled(&[&b, &a]), None, &ask(&seeds, "US", 10));
    assert_eq!(keys(picked.usable()), ["a", "b"]);
    assert_eq!(picked.usable()[1].exit.id, "isp-2");
    assert!(picked.left_out.is_empty() && picked.note().is_none());
}

#[test]
fn requests_take_turns_over_the_usable_sessions() {
    let seeds = [seed("isp", ProxyKind::Isp, None)];
    let all = [
        session("a", &seeds[0], 1),
        session("b", &seeds[0], 1),
        session("c", &seeds[0], 1),
    ];
    let all: Vec<&PooledSession> = all.iter().collect();
    let mut first = std::collections::HashMap::new();
    for turn in 0..9 {
        let picked = standing(pooled(&all), None, &ask(&seeds, "US", 10)).turned(turn);
        let key = picked.usable()[0].storage_key().to_string();
        *first.entry(key).or_insert(0) += 1;
        assert_eq!(picked.usable().len(), 3, "the others follow, in order");
    }
    assert_eq!(first.len(), 3);
    assert!(first.values().all(|n| *n == 3), "{first:?}");
}

#[test]
fn a_session_whose_exit_cannot_be_used_now_is_left_out_and_another_is_lent() {
    let mut seeds = vec![
        seed("isp-1", ProxyKind::Isp, None),
        seed("isp-2", ProxyKind::Isp, None),
    ];
    let (a, b) = (session("a", &seeds[0], 1), session("b", &seeds[1], 1));
    seeds[0].marks.down = true;
    let picked = standing(pooled(&[&a, &b]), None, &ask(&seeds, "US", 10));
    assert_eq!(keys(picked.usable()), ["b"], "the other session");
    assert_eq!(
        picked.left_out,
        [LeftOut {
            storage_key: "a".into(),
            seed: "isp-1".into()
        }]
    );
    // None usable: nothing to lend, and the plan says what was left out.
    seeds[1].marks.left_out = true;
    let picked = standing(pooled(&[&a, &b]), None, &ask(&seeds, "US", 10));
    assert!(picked.usable().is_empty());
    let note = picked.note().expect("said");
    assert!(
        note.contains("a goes out only through seed isp-1")
            && note.contains("b goes out only through seed isp-2")
            && note.contains("stay in the pool"),
        "{note}"
    );
    // A seed that is not healthy is not among the candidates at all.
    let picked = standing(pooled(&[&a]), None, &ask(&seeds[1..], "US", 10));
    assert_eq!(picked.left_out.len(), 1);
}

#[test]
fn a_session_is_picked_by_the_country_asked_for() {
    let seeds = [
        seed("us", ProxyKind::Isp, Some("US")),
        seed("de", ProxyKind::Isp, Some("DE")),
        seed("local", ProxyKind::Local, None),
    ];
    let us = session("us-1", &seeds[0], 1);
    let de = session("de-1", &seeds[1], 1);
    let home = session("home", &seeds[2], 1);
    let all = [&us, &de, &home];
    let lent = |country| keys_of(standing(pooled(&all), None, &ask(&seeds, country, 10)));
    assert_eq!(lent("de"), ["de-1"], "whatever the case");
    assert_eq!(lent("US"), ["us-1"]);
    // A seed comes out in FR but no session does: none is lent (the request goes out there without
    // one).
    let mut with_fr = seeds.to_vec();
    with_fr.push(seed("fr", ProxyKind::Isp, Some("FR")));
    let picked = standing(pooled(&all), None, &ask(&with_fr, "FR", 10));
    assert!(picked.usable().is_empty() && picked.left_out.is_empty());
    // Nothing comes out in JP, seed or session.
    assert_eq!(lent("JP").len(), 3);
    // The country of an exit is where its check came out, whatever its seed's market.
    let mut checked = seed("isp", ProxyKind::Isp, Some("CA"));
    checked.state.seed.market = Some(Country::from_static("US"));
    assert_eq!(
        session("ca", &checked, 1).country(),
        Some(Country::from_static("CA"))
    );
}

/// Where no seed the site may use comes out in the country asked for, the sessions whose own exits
/// do are its sessions.
#[test]
fn a_country_its_sessions_alone_come_out_in_lends_those() {
    let seeds = [
        seed("us", ProxyKind::Isp, Some("US")),
        seed("de", ProxyKind::Isp, Some("DE")),
    ];
    let us = session("us-1", &seeds[0], 1);
    let de = session("de-1", &seeds[1], 1);
    // The DE seed is down: it is no candidate, yet the session captured through it still comes out
    // in DE.
    let healthy = [seeds[0].clone()];
    let picked = standing(pooled(&[&us, &de]), None, &ask(&healthy, "DE", 10));
    assert!(picked.usable().is_empty(), "its seed cannot be used now");
    assert_eq!(picked.left_out.len(), 1);
    assert_eq!(picked.left_out[0].storage_key, "de-1");
}

fn keys_of(picked: Picked) -> Vec<String> {
    picked
        .usable()
        .iter()
        .map(|s| s.storage_key().to_string())
        .collect()
}

#[test]
fn a_session_past_the_sites_measured_lifetime_is_not_lent() {
    let seeds = [seed("isp", ProxyKind::Isp, None)];
    let old = session("old", &seeds[0], 0);
    let young = session("young", &seeds[0], 500_000);
    let at = |now, life| {
        keys_of(standing(
            pooled(&[&old, &young]),
            life,
            &ask(&seeds, "US", now),
        ))
    };
    assert_eq!(at(599_999, Some(600_000)), ["old", "young"]);
    assert_eq!(at(600_000, Some(600_000)), ["young"], "as old as it lives");
    assert_eq!(at(600_000, None), ["old", "young"], "not measured");
    // Not lent is not left out: nothing is said of it.
    let picked = standing(pooled(&[&old]), Some(1), &ask(&seeds, "US", 10));
    assert!(picked.usable().is_empty() && picked.note().is_none());
}

#[test]
fn a_session_that_ended_or_whose_exit_the_site_may_not_use_is_not_lent() {
    let seeds = [
        seed("rot", ProxyKind::Rotating, None),
        seed("local", ProxyKind::Local, None),
    ];
    // A rotating token's exit lasts its sticky window (600 s).
    let rot = session("rot", &seeds[0], 0);
    assert_eq!(rot.ends_at_ms(), 600_000);
    let home = session("home", &seeds[1], 0);
    assert_eq!(home.ends_at_ms(), 3_600_000, "its bundle's expiry");
    let at = |now, exits| {
        keys_of(standing(
            pooled(&[&rot, &home]),
            None,
            &Ask {
                country: Country::from_static("US"),
                seeds: &seeds,
                exits,
                now_ms: now,
            },
        ))
    };
    assert_eq!(at(599_999, Exits::Any), ["home", "rot"]);
    assert_eq!(at(600_000, Exits::Any), ["home"], "the window is over");
    assert!(at(3_600_000, Exits::Any).is_empty(), "expired");
    assert_eq!(at(1, Exits::Proxies), ["rot"], "not through the local IP");
    assert_eq!(at(1, Exits::Direct), ["home"], "a private host");
}

#[test]
fn a_step_carries_only_a_session_its_kind_can_present_through_an_exit_it_can_use() {
    let seeds = [
        seed("isp", ProxyKind::Isp, None),
        seed("local", ProxyKind::Local, None),
    ];
    let by_a = session("a", &seeds[0], 1);
    let mut by_b = session("b", &seeds[1], 1);
    by_b.session.scraper = heavy_b();
    let picked = standing(pooled(&[&by_a, &by_b]), None, &ask(&seeds, "US", 10));
    let key = |kind, class, proxies| {
        picked
            .for_step(&kind, class, proxies, &[])
            .map(|s| s.storage_key().to_string())
    };
    // Light and http present whichever browser captured it.
    assert_eq!(
        key(light_a(), EngineClass::Light, true).as_deref(),
        Some("a")
    );
    assert_eq!(
        key(light_a(), EngineClass::Http, true).as_deref(),
        Some("a")
    );
    // A browser only presents itself.
    assert_eq!(
        key(heavy_a(), EngineClass::Heavy, true).as_deref(),
        Some("a")
    );
    assert_eq!(
        key(heavy_b(), EngineClass::Heavy, true).as_deref(),
        Some("b")
    );
    // A kind that cannot route through a proxy goes out directly only.
    assert_eq!(
        key(light_a(), EngineClass::Light, false).as_deref(),
        Some("b")
    );
    assert_eq!(key(heavy_a(), EngineClass::Heavy, false), None);
}

#[test]
fn a_step_carries_no_session_its_task_found_dead() {
    let seeds = [seed("isp", ProxyKind::Isp, None)];
    let first = session("a", &seeds[0], 1);
    let second = session("b", &seeds[0], 2);
    let picked = standing(pooled(&[&first, &second]), None, &ask(&seeds, "US", 10));
    let carried = |dead: &[String]| {
        picked
            .for_step(&light_a(), EngineClass::Light, true, dead)
            .map(|s| s.storage_key().to_string())
    };
    let lent = carried(&[]).expect("a session is lent");
    let other = carried(std::slice::from_ref(&lent)).expect("the other is lent");
    assert_ne!(lent, other);
    assert_eq!(carried(&[lent, other]), None);
}
