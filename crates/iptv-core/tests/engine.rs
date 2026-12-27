mod support;
use iptv_core::{
    Access, Engine, Error, Item, ItemQuery, Kind, Progress, Sort, SourceType, Step, Target, Theme,
    playback::TrackChoice,
    progress::NextKind,
    time::now_ms,
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use std::{
    ops::ControlFlow::{Break, Continue},
    sync::{Arc, mpsc::channel},
    time::Duration,
};
use support::*;

fn ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

fn all(source_id: i64, kind: Kind) -> ItemQuery<'static> {
    ItemQuery { source_id, kind, category: None, sort: Sort::Provider, offset: 0, limit: 100 }
}

fn episode(id: &str) -> Target {
    Target::Episode { series_id: "301".into(), id: id.into() }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|part| part == needle.as_bytes())
}

#[test]
fn a_source_is_added_synchronised_and_browsed() {
    let bench = bench();
    let engine = &bench.engine;
    let source = engine.add_xtream(" Maison ", &format!("{}/", bench.provider.address), " alice ", PASSWORD).unwrap();
    assert_eq!((source.name.as_str(), source.source_type, source.synced_at), ("Maison", SourceType::Xtream, None));
    assert!(engine.needs_sync(source.id).unwrap());

    let mut steps = Vec::new();
    let report = engine
        .sync(source.id, |progress| {
            steps.push((progress.step, progress.live, progress.movies, progress.series));
            Continue(())
        })
        .unwrap();
    // Only the titles kept are counted.
    let expected = [
        (Step::Connecting, 0, 0, 0),
        (Step::Part(Kind::Live), 0, 0, 0),
        (Step::Part(Kind::Movie), 2, 0, 0),
        (Step::Part(Kind::Series), 2, 4, 0),
        (Step::Saving, 2, 4, 1),
    ];
    assert_eq!(steps, expected);
    assert_eq!((report.live, report.movies, report.series, report.skipped), (2, 4, 1, 1));
    assert!(!engine.needs_sync(source.id).unwrap());

    let live = engine.categories(source.id, Kind::Live).unwrap();
    let live: Vec<_> = live.iter().map(|c| (c.id.as_str(), c.name.as_str(), c.count)).collect();
    assert_eq!(live, [("1", "FR | Généralistes", 1), ("2", "Sport", 1)]);

    let channels = engine.items(&all(source.id, Kind::Live)).unwrap();
    assert_eq!(ids(&channels), ["101", "102"]);
    assert_eq!((channels[0].number, channels[0].archive_days), (Some(1), 7));
    assert_eq!(channels[1].image, None);

    let movies = |sort| engine.items(&ItemQuery { category: Some("10"), sort, ..all(source.id, Kind::Movie) }).unwrap();
    assert_eq!(ids(&movies(Sort::Provider)), ["201", "202", "203", "204"]);
    assert_eq!(ids(&movies(Sort::Recent)), ["201", "202", "203", "204"]);
    assert_eq!(ids(&movies(Sort::Rating)), ["201", "202", "203", "204"]);
    assert_eq!(ids(&movies(Sort::Name)), ["203", "201", "204", "202"]);
    let page = engine.items(&ItemQuery { offset: 1, limit: 2, ..all(source.id, Kind::Movie) }).unwrap();
    assert_eq!(ids(&page), ["202", "203"]);
}

#[test]
fn a_wrong_password_or_a_dead_server_adds_nothing() {
    let bench = bench();
    let engine = &bench.engine;
    let add = |server: &str, password: &str| engine.add_xtream("x", server, USER, password).unwrap_err();
    assert!(matches!(add(&bench.provider.address, "wrong"), Error::Rejected));
    assert!(matches!(add("http://127.0.0.1:9", PASSWORD), Error::Unreachable));
    assert!(matches!(add("ftp://x", PASSWORD), Error::InvalidAddress));
    assert!(matches!(add(&bench.provider.address, "  "), Error::MissingCredentials));
    bench.provider.set("login", Reply::Raw(200, "<html>".into()));
    assert!(matches!(add(&bench.provider.address, PASSWORD), Error::InvalidResponse));
    bench.provider.set("login", Reply::Raw(503, String::new()));
    assert!(matches!(add(&bench.provider.address, PASSWORD), Error::Http(503)));
    bench.provider.set("login", Reply::Raw(404, String::new()));
    assert!(matches!(add(&bench.provider.address, PASSWORD), Error::NothingThere));
    bench.provider.set("login", Reply::Cut);
    assert!(matches!(add(&bench.provider.address, PASSWORD), Error::Lost));
    bench.provider.set("login", Reply::Silence);
    assert!(matches!(add(&bench.provider.address, PASSWORD), Error::Timeout));
    assert!(engine.sources().unwrap().is_empty());
}

#[test]
fn no_message_ever_repeats_the_credentials() {
    let bench = bench();
    for reply in [
        Reply::Raw(500, String::new()),
        Reply::Cut,
        Reply::Raw(200, "{".into()),
        Reply::Redirect("http://127.0.0.1:9/x".into()),
    ] {
        bench.provider.set("login", reply);
        let error = bench.engine.add_xtream("x", &bench.provider.address, USER, PASSWORD).unwrap_err();
        let text = format!("{error} {error:?}");
        assert!(!text.contains(PASSWORD) && !text.contains(USER) && !text.contains("127.0.0.1"), "{text}");
    }
}

#[test]
fn the_same_account_is_only_added_once() {
    let bench = bench();
    let id = bench.source();
    let again = bench.engine.add_xtream("y", &bench.provider.address, USER, PASSWORD);
    assert!(matches!(again, Err(Error::AlreadyAdded)));
    // Changing the source itself is not adding it again.
    bench.engine.change_xtream(id, &bench.provider.address, USER, PASSWORD).unwrap();
    assert!(bench.engine.needs_sync(id).unwrap());
}

#[test]
fn a_blank_password_keeps_the_current_one() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let password = || match engine.access(id).unwrap() {
        Access::Xtream { password, .. } => password,
        Access::M3u { .. } => unreachable!("an Xtream source"),
    };
    engine.change_xtream(id, &bench.provider.address, USER, " ").unwrap();
    assert_eq!(password(), PASSWORD);
    let refused = engine.change_xtream(id, &bench.provider.address, USER, "wrong");
    assert!(matches!(refused, Err(Error::Rejected)));
    assert_eq!(password(), PASSWORD);
}

#[test]
fn a_catalogue_refused_for_a_moment_is_asked_for_again() {
    let bench = bench();
    let source = bench.engine.add_xtream("", &bench.provider.address, USER, PASSWORD).unwrap();
    let refusal = || Reply::Raw(404, String::new());
    bench.provider.set("get_live_categories", refusal());
    bench.provider.requests();
    // The provider changes its mind during the first pause.
    let mut told = 0;
    let report = bench.engine.sync(source.id, |progress| {
        told += usize::from(progress.step == Step::Part(Kind::Live));
        if told == 2 {
            bench.provider.json("get_live_categories", json!([{"category_id": "1", "category_name": "News"}]));
        }
        Continue(())
    });
    assert_eq!(report.unwrap().live, 2);
    assert_eq!(bench.provider.requests()[..3], ["login", "get_live_categories", "get_live_categories"]);

    // Not for ever, and not once told to stop.
    bench.provider.set("get_live_categories", refusal());
    assert!(matches!(bench.engine.sync(source.id, |_| Continue(())), Err(Error::NothingThere)));
    assert_eq!(bench.provider.requests().len(), 4);
    let mut told = 0;
    let stopped = bench.engine.sync(source.id, |progress| {
        told += usize::from(progress.step == Step::Part(Kind::Live));
        if told == 2 { Break(()) } else { Continue(()) }
    });
    assert!(matches!(stopped, Err(Error::Stopped)));
    assert_eq!(bench.provider.requests().len(), 2);
}

#[test]
fn a_failed_synchronisation_keeps_the_catalogue() {
    let bench = bench();
    let id = bench.source();
    let sync = || bench.engine.sync(id, |_| Continue(()));
    for (key, reply) in [
        ("get_series", Reply::Cut),
        ("get_series", Reply::Raw(500, String::new())),
        ("get_series", Reply::Raw(200, "[{\"series_id\": 1".into())),
        ("get_vod_streams", Reply::Json(json!({"user_info": {"auth": 0}}))),
    ] {
        bench.provider.set(key, reply);
        assert!(sync().is_err());
        assert_eq!(bench.engine.items(&all(id, Kind::Movie)).unwrap().len(), 4);
    }
    for key in ["get_live_streams", "get_vod_streams", "get_series"] {
        bench.provider.json(key, json!([]));
    }
    assert!(matches!(sync(), Err(Error::EmptyCatalog)));
    assert_eq!(bench.engine.items(&all(id, Kind::Live)).unwrap().len(), 2);
}

#[test]
fn a_provider_without_some_parts_is_accepted() {
    let bench = bench();
    let source = bench.engine.add_xtream("x", &bench.provider.address, USER, PASSWORD).unwrap();
    bench.provider.json("get_series_categories", Value::Null);
    bench.provider.json("get_series", json!(false));
    // Some panels send an object instead of a list.
    bench.provider.json("get_live_streams", json!({"0": {"stream_id": 101, "name": "Une", "category_id": "1"}}));
    let report = bench.engine.sync(source.id, |_| Continue(())).unwrap();
    assert_eq!((report.live, report.movies, report.series), (1, 4, 0));
}

#[test]
fn a_new_catalogue_replaces_the_old_one_and_keeps_the_user_s_own() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    engine.set_favorite(id, Kind::Movie, "201", true).unwrap();
    engine.set_favorite(id, Kind::Movie, "203", true).unwrap();
    engine.pin_category(id, Kind::Movie, "10", true).unwrap();
    bench
        .provider
        .json("get_vod_streams", json!([{"stream_id": 203, "name": "Spider-Man (2002)", "category_id": "10"}]));
    engine.sync(id, |_| Continue(())).unwrap();
    assert_eq!(ids(&engine.items(&all(id, Kind::Movie)).unwrap()), ["203"]);
    let mut favorites: Vec<_> =
        engine.favorites().unwrap().into_iter().map(|entry| (entry.item.name, entry.available)).collect();
    favorites.sort();
    assert_eq!(favorites, [("Spider-Man (2002)".into(), true), ("Spider-Man: No Way Home".into(), false)]);
    assert!(engine.categories(id, Kind::Movie).unwrap()[0].pinned);
}

#[test]
fn changing_the_source_during_a_synchronisation_discards_it() {
    let bench = bench();
    let id = bench.source();
    let result = bench.engine.sync(id, |progress| {
        if progress.step == Step::Part(Kind::Series) {
            bench.engine.change_xtream(id, &bench.provider.address, USER, PASSWORD).unwrap();
        }
        Continue(())
    });
    assert!(matches!(result, Err(Error::SourceChanged)));
    let result = bench.engine.sync(id, |progress| {
        if progress.step == Step::Part(Kind::Live) {
            assert!(matches!(bench.engine.sync(id, |_| Continue(())), Err(Error::Busy)));
        }
        Continue(())
    });
    assert!(result.is_ok());
}

#[test]
fn a_long_catalogue_is_counted_as_it_is_read_and_can_be_stopped() {
    let bench = bench();
    let engine = &bench.engine;
    let films: Vec<_> =
        (0..60_000).map(|n| json!({"stream_id": n, "name": format!("Film {n}"), "category_id": "10"})).collect();
    bench.provider.json("get_vod_streams", json!(films));
    let id = engine.add_xtream("x", &bench.provider.address, USER, PASSWORD).unwrap().id;
    assert!(!engine.has_catalog(id).unwrap());

    let result = engine.sync(id, |progress| if progress.movies > 0 { Break(()) } else { Continue(()) });
    assert!(matches!(result, Err(Error::Stopped)));
    assert!(!engine.has_catalog(id).unwrap() && engine.needs_sync(id).unwrap());

    let mut counts = Vec::new();
    let mut count = |progress: Progress| {
        counts.push(progress.movies);
        Continue(())
    };
    engine.sync(id, &mut count).unwrap();
    assert!(counts.is_sorted() && counts.iter().any(|count| (1..60_000).contains(count)), "{counts:?}");
    assert_eq!(counts.last(), Some(&60_000));
    assert!(engine.has_catalog(id).unwrap());
}

#[test]
fn a_long_m3u_file_is_counted_while_it_is_checked() {
    let bench = bench();
    let line = |n| {
        format!("#EXTINF:-1 group-title=\"Drames\",Show {} S01E0{}\nhttp://cdn.example/{n}.mkv\n", n / 9, n % 9 + 1)
    };
    bench.provider.set("/list.m3u", Reply::Raw(200, (0..45_000).map(line).collect()));
    let address = format!("{}/list.m3u", bench.provider.address);
    let mut counts = Vec::new();
    let source = bench.engine.add_m3u("", &address, |progress| {
        counts.push(progress.series);
        Continue(())
    });
    let id = source.unwrap().id;
    assert!(counts.is_sorted() && counts.iter().any(|count| (1..5_000).contains(count)), "{counts:?}");
    assert_eq!(bench.engine.sync(id, |_| Continue(())).unwrap().series, 5_000);

    let stopped = bench.engine.add_m3u("", &format!("{address}?again"), |_| Break(()));
    assert!(matches!(stopped, Err(Error::Stopped)));
    assert_eq!(bench.engine.sources().unwrap().len(), 1);
}

#[test]
fn search_ranks_matches_and_ignores_accents() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let search = |query: &str| engine.search(id, query, &Kind::ALL, 10).unwrap();
    assert_eq!(ids(&search("spider man")), ["203", "201", "202"]);
    assert_eq!(ids(&search("MAN amaz")), ["202"]);
    assert_eq!(ids(&search("chaine")), ["101"]);
    assert_eq!(ids(&search("bureau")), ["301"]);
    assert_eq!(ids(&search("b")), [""; 0]);
    assert_eq!(ids(&search("100% _ ' \"")), [""; 0]);
    assert_eq!(engine.search(id, "spider", &[Kind::Movie], 2).unwrap().len(), 2);
    assert!(engine.search(id, "spider", &[Kind::Live], 10).unwrap().is_empty());
}

#[test]
fn search_stays_inside_a_category() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let search = |category: &str| engine.search_category(id, Kind::Movie, category, "spider", 10);
    assert_eq!(ids(&search("11").unwrap()), ["204"]);
    assert_eq!(search("10").unwrap().len(), 4);
    engine.hide_category(id, Kind::Movie, "11", true).unwrap();
    assert!(matches!(search("11"), Err(Error::Blocked)));
}

#[test]
fn a_channel_comes_with_those_of_its_category() {
    let bench = bench();
    let channel = |id: i64, categories: &[i64]| json!({"stream_id": id, "name": "C", "category_ids": categories});
    let list = json!([channel(1, &[2]), channel(2, &[1, 2]), channel(3, &[1])]);
    bench.provider.json("get_live_streams", list);
    let (id, engine) = (bench.source(), &bench.engine);
    let beside = |channel: &str, category| engine.channels_beside(id, channel, category).unwrap();
    assert_eq!(ids(&beside("2", Some("2"))), ["1", "2"]);
    assert_eq!(ids(&beside("2", None)), ["2", "3"], "its first category");
    assert_eq!(ids(&beside("3", Some("2"))), ["2", "3"], "not in that one");
    assert!(beside("9", None).is_empty());
    engine.hide_category(id, Kind::Live, "1", true).unwrap();
    assert_eq!(ids(&beside("2", None)), ["1", "2"]);
    assert!(beside("3", None).is_empty());
}

#[test]
fn a_saved_title_keeps_its_date() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let before = now_ms() / 1000;
    engine.set_favorite(id, Kind::Movie, "203", true).unwrap();
    let saved_at = engine.favorites().unwrap()[0].saved_at;
    assert!((before..=now_ms() / 1000).contains(&saved_at));
}

#[test]
fn a_change_to_a_list_can_be_taken_back() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let added = engine.set_favorite(id, Kind::Movie, "203", true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    engine.set_favorite(id, Kind::Movie, "201", true).unwrap();
    let all = engine.favorites().unwrap();

    // Back at its place, even when the provider dropped it meanwhile.
    let removed = engine.set_favorite(id, Kind::Movie, "203", false).unwrap();
    bench.provider.json("get_vod_streams", json!([{"stream_id": 201, "name": "Alone", "category_id": "10"}]));
    engine.sync(id, |_| Continue(())).unwrap();
    engine.restore(removed).unwrap();
    let back: Vec<_> = engine.favorites().unwrap().into_iter().map(|entry| (entry.item.id, entry.available)).collect();
    assert_eq!(all.iter().map(|entry| entry.item.id.as_str()).collect::<Vec<_>>(), ["201", "203"]);
    assert_eq!(back, [("201".into(), true), ("203".into(), false)]);

    engine.restore(added).unwrap();
    assert_eq!(engine.favorites().unwrap().len(), 1);
}

#[test]
fn hidden_and_adult_categories_are_left_out_everywhere() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    engine.set_favorite(id, Kind::Movie, "204", true).unwrap();
    let names = |hidden: bool| {
        let list = if hidden { engine.hidden_categories(id, Kind::Movie) } else { engine.categories(id, Kind::Movie) };
        list.unwrap().into_iter().map(|category| category.name).collect::<Vec<_>>()
    };

    // A hidden category hides the titles that are nowhere else.
    engine.hide_category(id, Kind::Movie, "10", true).unwrap();
    assert_eq!((names(false), names(true)), (vec!["Films X".to_string()], vec!["Action".to_string()]));
    assert_eq!(ids(&engine.search(id, "spider", &[Kind::Movie], 10).unwrap()), ["204"]);
    let open = engine.items(&ItemQuery { category: Some("10"), ..all(id, Kind::Movie) });
    assert!(matches!(open, Err(Error::Blocked)));
    assert!(matches!(engine.movie(id, "203"), Err(Error::Blocked)));
    // The same id in another kind is another category.
    assert_eq!(engine.items(&all(id, Kind::Live)).unwrap().len(), 2);
    engine.hide_category(id, Kind::Movie, "10", false).unwrap();

    // The adult lock hides a title that has any adult category.
    engine.lock_adult("2580").unwrap();
    assert_eq!((names(false), names(true)), (vec!["Action".to_string()], vec![]));
    assert_eq!(ids(&engine.items(&all(id, Kind::Movie)).unwrap()), ["201", "202", "203"]);
    assert!(engine.favorites().unwrap().is_empty());
    let target = Target::Movie { id: "204".into() };
    assert!(matches!(engine.address(id, &target), Err(Error::Blocked)));
    assert!(matches!(engine.address(id, &Target::Movie { id: "999".into() }), Err(Error::Blocked)));
    engine.unlock_adult("2580").unwrap();
    assert_eq!(engine.favorites().unwrap().len(), 1);
}

#[test]
fn the_home_page_has_what_was_watched_and_what_is_new() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let wait = || std::thread::sleep(std::time::Duration::from_millis(3));
    for channel in ["101", "102", "gone", "101"] {
        engine.channel_watched(id, channel).unwrap();
        wait();
    }
    // Once each, and only those the provider has.
    assert_eq!(ids(&engine.recent_channels(10).unwrap()), ["101", "102"]);
    assert_eq!(ids(&engine.recent_channels(1).unwrap()), ["101"]);
    // A film without a date is not new.
    assert_eq!(ids(&engine.recently_added(Kind::Movie, 10).unwrap()), ["201", "202", "203"]);
    assert_eq!(ids(&engine.recently_added(Kind::Movie, 1).unwrap()), ["201"]);

    engine.hide_category(id, Kind::Live, "1", true).unwrap();
    engine.hide_category(id, Kind::Movie, "10", true).unwrap();
    assert_eq!(ids(&engine.recent_channels(10).unwrap()), ["102"]);
    assert!(engine.recently_added(Kind::Movie, 10).unwrap().is_empty());
    engine.sync(id, |_| Continue(())).unwrap();
    engine.hide_category(id, Kind::Live, "1", false).unwrap();
    assert_eq!(ids(&engine.recent_channels(10).unwrap()), ["101", "102"]);
}

#[test]
fn addresses_are_built_for_the_player() {
    let bench = bench();
    let id = bench.source();
    let address = |target: Target| bench.engine.address(id, &target).unwrap().reveal().to_owned();
    let base = &bench.provider.address;
    assert_eq!(address(Target::Live { id: "101".into() }), format!("{base}/live/alice/s3cret-pass/101.ts"));
    assert_eq!(address(Target::Movie { id: "201".into() }), format!("{base}/movie/alice/s3cret-pass/201.mkv"));
    // The list did not give this film's container: its page does.
    assert_eq!(address(Target::Movie { id: "203".into() }), format!("{base}/movie/alice/s3cret-pass/203.avi"));
    assert_eq!(address(episode("402")), format!("{base}/series/alice/s3cret-pass/402.mkv"));
    assert!(matches!(bench.engine.address(id, &episode("999")), Err(Error::NotFound)));
    let link = |target: Target| bench.engine.link(id, &target).unwrap().reveal().to_owned();
    assert_eq!(link(Target::Live { id: "101".into() }), format!("{base}/live/alice/s3cret-pass/101.m3u8"));
    assert_eq!(link(Target::Movie { id: "201".into() }), format!("{base}/movie/alice/s3cret-pass/201.mkv"));
    assert_eq!(link(episode("402")), format!("{base}/series/alice/s3cret-pass/402.mkv"));
    let past = Target::CatchUp { id: "101".into(), start: 1_794_139_200, minutes: 60 };
    assert_eq!(address(past), format!("{base}/timeshift/alice/s3cret-pass/60/2026-11-08:12-00/101.ts"));
}

#[test]
fn pages_are_kept_and_survive_an_absent_provider() {
    let bench = bench();
    let id = bench.source();
    let has_page = || bench.engine.has_page(id, Kind::Series, "301").unwrap();
    assert!(!has_page());
    let series = bench.engine.series(id, "301").unwrap();
    assert_eq!(series.episodes().count(), 4);
    assert!(has_page());
    bench.engine.series(id, "301").unwrap();
    assert_eq!(bench.provider.requests(), ["get_series_info"], "the second time comes from the database");
}

/// Makes the pages kept old enough to be asked for again. How many.
fn age_pages(bench: &Bench) -> usize {
    let database = rusqlite::Connection::open(bench.folder.path().join("iptv.db")).unwrap();
    database.execute("UPDATE details SET fetched_at = 0", []).unwrap()
}

#[test]
fn an_old_page_waits_for_no_provider() {
    for trouble in [Reply::Silence, Reply::Cut, Reply::Raw(500, String::new())] {
        let bench = bench();
        let (id, engine) = (bench.source(), &bench.engine);
        engine.series(id, "301").unwrap();
        let film = engine.movie(id, "203").unwrap();
        age_pages(&bench);
        bench.provider.requests();
        bench.provider.set("get_series_info", trouble);

        assert!(engine.has_page(id, Kind::Series, "301").unwrap());
        assert_eq!(engine.series_kept(id, "301").unwrap().episodes().count(), 4);
        assert_eq!(engine.movie_kept(id, "203").unwrap(), film);
        engine.address(id, &episode("402")).unwrap();
        engine.address(id, &Target::Movie { id: "203".into() }).unwrap();
        assert!(bench.provider.requests().is_empty());

        // Two openings of the page, one request between them.
        std::thread::scope(|scope| {
            let renewals = [(); 2].map(|()| scope.spawn(|| engine.renew_page(id, Kind::Series, "301").unwrap()));
            assert_eq!(renewals.map(|renewal| renewal.join().unwrap()), [false, false]);
        });
        assert!(!engine.renew_page(id, Kind::Series, "301").unwrap(), "it just failed");
        assert_eq!(engine.series_kept(id, "301").unwrap().episodes().count(), 4);
        assert_eq!(bench.provider.requests(), ["get_series_info"]);
    }
}

#[test]
fn an_old_page_follows_its_provider_once_renewed() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let renew = || engine.renew_page(id, Kind::Series, "301").unwrap();
    assert!(!renew(), "never read, it is not there to renew");
    engine.series(id, "301").unwrap();
    assert!(!renew(), "still recent");
    assert_eq!(bench.provider.requests(), ["get_series_info"]);

    age_pages(&bench);
    bench.provider.json("get_series_info", series_info(4));
    assert!(renew());
    assert_eq!(engine.series_kept(id, "301").unwrap().episodes().count(), 5);
    engine.address(id, &episode("404")).unwrap();
    assert!(!renew(), "recent again");
    assert_eq!(bench.provider.requests(), ["get_series_info"]);
}

#[test]
fn an_episode_is_looked_for_at_the_provider_when_the_old_page_lacks_it() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    engine.series(id, "301").unwrap();
    age_pages(&bench);
    bench.provider.requests();
    bench.provider.json("get_series_info", series_info(2));
    engine.address(id, &episode("403")).unwrap();
    assert!(bench.provider.requests().is_empty(), "removed since, but not known yet");
    assert!(engine.renew_page(id, Kind::Series, "301").unwrap());
    assert!(matches!(engine.address(id, &episode("403")), Err(Error::NotFound)));

    age_pages(&bench);
    bench.provider.json("get_series_info", series_info(3));
    bench.provider.requests();
    engine.address(id, &episode("403")).unwrap();
    assert_eq!(bench.provider.requests(), ["get_series_info"], "added since");
}

#[test]
fn an_old_page_that_did_not_change_is_not_shown_again() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    engine.movie(id, "203").unwrap();
    age_pages(&bench);
    bench.provider.requests();
    for _ in 0..2 {
        assert!(!engine.renew_page(id, Kind::Movie, "203").unwrap());
    }
    assert_eq!(bench.provider.requests(), ["get_vod_info"]);
}

#[test]
fn a_film_without_a_page_opens_with_what_the_catalogue_says() {
    let bench = bench();
    let id = bench.source();
    let target = Target::Movie { id: "203".into() };
    for reply in [
        Reply::Raw(500, String::new()),
        Reply::Raw(200, String::new()),
        Reply::Json(json!([])),
        Reply::Json(json!({"info": [], "movie_data": []})),
    ] {
        bench.provider.set("get_vod_info", reply);
        let movie = bench.engine.movie(id, "203").unwrap();
        assert_eq!((movie.details.name.as_str(), movie.extension.as_str()), ("Spider-Man", "mp4"));
        assert!(!bench.engine.has_page(id, Kind::Movie, "203").unwrap());
        assert!(bench.engine.address(id, &target).unwrap().reveal().ends_with("/203.mp4"));
        assert!(matches!(
            bench.engine.movie(id, "999"),
            Err(Error::Http(500) | Error::InvalidResponse | Error::NotFound)
        ));
    }
    // It was not kept in the place of the real one.
    bench.provider.json("get_vod_info", json!({"info": {"plot": "Un film."}, "movie_data": []}));
    assert_eq!(bench.engine.movie(id, "203").unwrap().details.plot, "Un film.");
}

#[test]
fn an_address_without_a_scheme_is_never_used_in_clear_unasked() {
    let bench = bench();
    let place = bench.provider.address.strip_prefix("http://").unwrap();
    let add = |server: &str| bench.engine.add_xtream("x", server, USER, PASSWORD);
    bench.provider.requests();
    assert!(matches!(add(place), Err(Error::NotSecure)));
    // It was only looked at, without the account.
    assert_eq!(bench.provider.requests(), ["/"]);
    assert!(matches!(add("127.0.0.1:9"), Err(Error::Unreachable)));
    let id = add(&format!("http://{place}")).unwrap().id;
    assert!(matches!(bench.engine.change_xtream(id, place, USER, PASSWORD), Err(Error::NotSecure)));
}

#[test]
fn an_account_that_ended_says_so() {
    let bench = bench();
    let login = |status: &str, until: i64| {
        bench.provider.json("login", json!({"user_info": {"auth": 1, "status": status, "exp_date": until}}));
    };
    let add = || bench.engine.add_xtream("x", &bench.provider.address, USER, PASSWORD);
    login("Expired", 1_500_000_000);
    assert!(matches!(add(), Err(Error::Expired)));
    login("Banned", 0);
    assert!(matches!(add(), Err(Error::AccountBlocked)));

    // A date in the past alone refuses nothing, but explains an empty catalogue.
    login("Active", 1_500_000_000);
    let id = add().unwrap().id;
    let sync = || bench.engine.sync(id, |_| Continue(()));
    sync().unwrap();
    for key in ["get_live_streams", "get_vod_streams", "get_series"] {
        bench.provider.json(key, json!([]));
    }
    assert!(matches!(sync(), Err(Error::Expired)));
    bench.provider.set("get_live_streams", Reply::Json(json!({"user_info": {"auth": 0}})));
    assert!(matches!(sync(), Err(Error::Expired)));
    login("Active", 1_893_456_000);
    assert!(matches!(sync(), Err(Error::Rejected)));
}

#[test]
fn a_series_goes_from_one_episode_to_the_next() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let series = engine.series(id, "301").unwrap();
    let next = || engine.next_episode(id, &series).unwrap().unwrap();
    let shelf = || {
        let entries = engine.continue_watching(10).unwrap();
        entries.into_iter().map(|e| (e.id, e.episode.map_or(String::new(), |e| e.1), e.position)).collect::<Vec<_>>()
    };
    let one = |label: &str, position| vec![("301".to_string(), label.to_string(), position)];
    assert_eq!(next(), ("401".into(), NextKind::Start));
    assert!(shelf().is_empty());

    engine.save_progress(id, &episode("401"), 300., 1000.).unwrap();
    assert_eq!(next(), ("401".into(), NextKind::Resume));
    assert_eq!(shelf(), one("S1 E01", 300));
    let resume = engine.resume(id, &episode("401")).unwrap().unwrap();
    assert_eq!((resume.position, resume.duration, resume.completed), (300, 1000, false));

    std::thread::sleep(std::time::Duration::from_millis(5));
    engine.save_progress(id, &episode("403"), 990., 1000.).unwrap();
    assert_eq!(next(), ("501".into(), NextKind::Next));
    assert_eq!(shelf(), one("S2 E01", 0));
    let kept = engine.continue_watching_kept(10).unwrap().remove(0);
    assert_eq!(kept.episode.unwrap().1, "S2 E01", "known without asking the provider");

    engine.mark_episodes(id, "301", &["501", "ignored"], true).unwrap();
    assert!(shelf().is_empty(), "nothing is left after the last episode");
    assert_eq!(next(), ("401".into(), NextKind::Rewatch));

    engine.mark_episodes(id, "301", &["401", "402", "403"], false).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    engine.mark_episodes(id, "301", &["401", "402"], true).unwrap();
    assert_eq!(next(), ("403".into(), NextKind::Next));

    // Taken back, a change leaves things as they were.
    let watched = engine.series_progress(id, "301").unwrap();
    let marked = engine.mark_episodes(id, "301", &["403", "501"], true).unwrap();
    engine.restore(marked).unwrap();
    assert_eq!(engine.series_progress(id, "301").unwrap(), watched);

    let forgotten = engine.forget_progress(id, Kind::Series, "301").unwrap();
    assert!(engine.series_progress(id, "301").unwrap().is_empty());
    engine.restore(forgotten).unwrap();
    assert_eq!(engine.series_progress(id, "301").unwrap(), watched);
}

#[test]
fn a_silent_provider_is_waited_for_once() {
    let bench = bench();
    bench.provider.json(
        "get_series",
        json!([
            {"series_id": 301, "name": "Le Bureau", "category_id": "20"},
            {"series_id": 302, "name": "Engrenages", "category_id": "20"}
        ]),
    );
    let (id, engine) = (bench.source(), &bench.engine);
    for series in ["301", "302"] {
        engine.series(id, series).unwrap();
        engine.mark_episodes(id, series, &["401"], true).unwrap();
    }
    assert_eq!(age_pages(&bench), 2);
    bench.provider.requests();
    bench.provider.set("get_series_info", Reply::Silence);

    let entries = engine.continue_watching(10).unwrap();
    let labels: Vec<_> = entries.into_iter().map(|entry| entry.episode.unwrap().1).collect();
    assert_eq!(labels, ["S1 E02", "S1 E02"]);
    assert_eq!(bench.provider.requests(), ["get_series_info"]);
}

#[test]
fn films_are_continued_until_they_are_watched() {
    let bench = bench();
    let (id, engine) = (bench.source(), &bench.engine);
    let film = |id: &str| Target::Movie { id: id.into() };
    let shelf = || engine.continue_watching(10).unwrap().into_iter().map(|e| (e.id, e.position)).collect::<Vec<_>>();
    engine.save_progress(id, &film("201"), 600.7, 7200.).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    engine.save_progress(id, &film("202"), 60., 7200.).unwrap();
    assert_eq!(shelf(), [("202".into(), 60), ("201".into(), 600)]);
    assert_eq!(engine.continue_watching(1).unwrap().len(), 1);
    engine.save_progress(id, &film("202"), 9999., 7200.).unwrap();
    assert_eq!(shelf(), [("201".into(), 600)]);
    engine.forget_progress(id, Kind::Movie, "201").unwrap();
    assert!(shelf().is_empty());
    // A channel has no position, and nonsense is not saved.
    engine.save_progress(id, &Target::Live { id: "101".into() }, 60., 0.).unwrap();
    engine.save_progress(id, &film("201"), f64::NAN, 10.).unwrap();
    assert!(shelf().is_empty());
    assert!(matches!(engine.save_progress(id, &film("999"), 60., 100.), Err(Error::NotFound)));
}

#[test]
fn the_guide_and_the_account_are_read() {
    let bench = bench();
    let id = bench.source();
    bench.provider.json(
        "get_short_epg",
        json!({"epg_listings": [
            {"title": "Sm91cm5hbA==", "description": "", "start_timestamp": "100", "stop_timestamp": "200"}
        ]}),
    );
    assert_eq!(bench.engine.guide(id, "101", 4).unwrap()[0].title, "Journal");
    let account = bench.engine.account(id).unwrap().unwrap();
    assert_eq!(
        (account.status.as_str(), account.expires_at, account.max_connections),
        ("Active", Some(1893456000), Some(2))
    );
}

#[test]
fn settings_are_kept_between_runs() {
    let bench = bench();
    let path = bench.folder.path().join("iptv.db");
    assert_eq!(bench.engine.settings().unwrap().volume, 100.);
    assert_eq!(bench.engine.settings().unwrap().theme, Theme::Dark);
    bench.engine.update_settings(|settings| (settings.volume, settings.auto_next) = (250., false)).unwrap();
    bench.engine.update_settings(|settings| settings.theme = Theme::Light).unwrap();
    let french = Some(TrackChoice { language: "fra".into(), title: None });
    bench.engine.update_settings(|settings| settings.audio = french.clone()).unwrap();
    let again = Engine::open(&path, bench.vault.clone(), options()).unwrap();
    let settings = again.settings().unwrap();
    assert_eq!((settings.volume, settings.auto_next, settings.theme), (100., false, Theme::Light));
    assert_eq!((settings.audio, settings.subtitle), (french, None));
}

#[test]
fn the_place_left_is_kept_and_only_found_while_it_is_open() {
    use iptv_core::{Place, Screen};
    let bench = bench();
    let id = bench.source();
    let engine = &bench.engine;
    let place =
        Place { source: Some(id), screen: Screen::Title { source_id: id, kind: Kind::Movie, id: "203".into() } };
    engine.update_settings(|settings| settings.place = place.clone()).unwrap();
    let path = bench.folder.path().join("iptv.db");
    let again = Engine::open(&path, bench.vault.clone(), options()).unwrap();
    assert_eq!(again.settings().unwrap().place, place);

    let film = |id_of: &str| engine.item(id, Kind::Movie, id_of).unwrap().map(|item| item.name);
    let category = |id_of: &str| engine.category_name(id, Kind::Movie, id_of).unwrap();
    assert_eq!(film("203").as_deref(), Some("Spider-Man"));
    assert_eq!(category("10").as_deref(), Some("Action"));
    assert_eq!((film("999"), category("99")), (None, None));
    engine.hide_category(id, Kind::Movie, "10", true).unwrap();
    assert_eq!((film("203"), category("10")), (None, None));
    engine.hide_category(id, Kind::Movie, "10", false).unwrap();
    engine.remove_source(id).unwrap();
    assert_eq!((film("203"), category("10")), (None, None));
}

#[test]
fn a_place_of_another_version_does_not_lose_the_settings() {
    let bench = bench();
    bench.engine.update_settings(|settings| (settings.volume, settings.theme) = (40., Theme::Light)).unwrap();
    let db = rusqlite::Connection::open(bench.folder.path().join("iptv.db")).unwrap();
    let change = r#"UPDATE settings SET json = json_set(json, '$.place', json('{"source":1,"screen":"guide"}'))"#;
    assert_eq!(db.execute(change, []).unwrap(), 1);
    let settings = bench.engine.settings().unwrap();
    assert_eq!((settings.volume, settings.theme, settings.place), (40., Theme::Light, iptv_core::Place::default()));
}

#[test]
fn the_password_never_reaches_the_disk() {
    let bench = bench();
    let id = bench.source();
    let text = format!(
        "#EXTM3U\n#EXTINF:-1 group-title=\"Info\" tvg-logo=\"http://h/{PASSWORD}/a.png\",Une\n{0}/live/{USER}/{PASSWORD}/1.ts\n\
         #EXTINF:-1 group-title=\"Drames\",Show S01E01\n{0}/series/{USER}/{PASSWORD}/2.mkv\n",
        bench.provider.address
    );
    bench.provider.set("/get.php", Reply::Raw(200, text));
    let url = format!("{}/get.php?username={USER}&password={PASSWORD}", bench.provider.address);
    let m3u = bench.engine.add_m3u("Fichier", &url, |_| Continue(())).unwrap();
    bench.engine.sync(m3u.id, |_| Continue(())).unwrap();
    for target in [Target::Live { id: "101".into() }, episode("401")] {
        bench.engine.address(id, &target).unwrap();
    }
    let files = bench.files();
    assert!(contains(&files, "Maison"), "the check below reads the right files");
    assert!(!contains(&files, PASSWORD));
    assert!(!contains(&files, USER));
}

#[test]
fn an_m3u_file_is_browsed_and_played() {
    let bench = bench();
    let engine = &bench.engine;
    bench.provider.set(
        "/list.m3u",
        Reply::Raw(
            200,
            "#EXTM3U\n\
        #EXTINF:-1 group-title=\"Info\",Une\nhttp://cdn.example/1.ts?token=abc\n\
        #EXTINF:-1 group-title=\"Films\",Heat\nhttp://cdn.example/heat.mkv\n\
        #EXTINF:-1 group-title=\"Drames\",Show S01E02\nhttp://cdn.example/s/2.mkv\n\
        #EXTINF:-1 group-title=\"Drames\",Show S01E01 - Début\nhttp://cdn.example/s/1.mkv\n"
                .into(),
        ),
    );
    let source = engine.add_m3u("", &format!("{}/list.m3u", bench.provider.address), |_| Continue(())).unwrap();
    assert_eq!((source.name.as_str(), source.source_type), ("127.0.0.1", SourceType::M3u));
    let id = source.id;
    engine.sync(id, |_| Continue(())).unwrap();
    assert_eq!(bench.provider.requests(), ["/list.m3u"], "adding and synchronising read the file once");
    engine.sync(id, |_| Continue(())).unwrap();
    assert_eq!(bench.provider.requests(), ["/list.m3u"], "a refresh reads it again");
    let first = |kind| engine.items(&all(id, kind)).unwrap().remove(0);

    let channel = Target::Live { id: first(Kind::Live).id };
    assert_eq!(engine.address(id, &channel).unwrap().reveal(), "http://cdn.example/1.ts?token=abc");
    assert!(engine.guide(id, &first(Kind::Live).id, 3).unwrap().is_empty());
    assert_eq!(engine.movie(id, &first(Kind::Movie).id).unwrap().details.name, "Heat");
    assert!(engine.has_page(id, Kind::Movie, &first(Kind::Movie).id).unwrap(), "a file has nothing more to give");

    age_pages(&bench);
    bench.provider.requests();
    let show = engine.series_kept(id, &first(Kind::Series).id).unwrap();
    assert!(!engine.renew_page(id, Kind::Series, &show.id).unwrap());
    assert!(bench.provider.requests().is_empty(), "the file is the only page there is");
    let episodes: Vec<_> = show.episodes().map(|(_, e)| (e.number, e.title.clone(), e.id.clone())).collect();
    assert_eq!((episodes[0].0, episodes[0].1.as_str()), (1, "Début"));
    let target = Target::Episode { series_id: show.id.clone(), id: episodes[0].2.clone() };
    assert_eq!(engine.address(id, &target).unwrap().reveal(), "http://cdn.example/s/1.mkv");
    engine.save_progress(id, &target, 95., 100.).unwrap();
    let next = engine.continue_watching(5).unwrap().remove(0);
    assert_eq!((next.name.as_str(), next.episode.unwrap().1.as_str()), ("Show", "S1 E02"));
}

#[test]
fn a_file_refused_with_884_becomes_an_xtream_source() {
    let bench = bench();
    let refused = Reply::Raw(884, String::new());
    bench.provider.set("/get.php", refused.clone());
    bench.provider.set("/list.m3u", refused);
    let base = &bench.provider.address;
    let add = |address: String| bench.engine.add_m3u("x", &address, |_| Continue(()));
    assert!(matches!(add(format!("{base}/list.m3u")), Err(Error::PlaylistRefused)));
    assert!(matches!(add(format!("{base}/get.php?username={USER}&password=wrong")), Err(Error::Rejected)));
    let source = add(format!("{base}/get.php?username={USER}&password={PASSWORD}&type=m3u_plus")).unwrap();
    assert_eq!(source.source_type, SourceType::Xtream);
    assert_eq!(bench.engine.sync(source.id, |_| Continue(())).unwrap().movies, 4);
}

#[test]
fn removing_a_source_forgets_everything_about_it() {
    let bench = bench();
    let id = bench.source();
    bench.engine.set_favorite(id, Kind::Live, "101", true).unwrap();
    bench.engine.save_progress(id, &Target::Movie { id: "201".into() }, 60., 100.).unwrap();
    bench.engine.remove_source(id).unwrap();
    assert!(bench.engine.sources().unwrap().is_empty());
    assert!(bench.engine.favorites().unwrap().is_empty());
    assert!(bench.engine.continue_watching(5).unwrap().is_empty());
    assert!(matches!(bench.engine.sync(id, |_| Continue(())), Err(Error::NotFound)));
}

#[test]
fn a_lost_vault_is_explained_and_repaired_by_typing_the_account_again() {
    let bench = bench();
    let id = bench.source();
    let path = bench.folder.path().join("iptv.db");
    let engine = Engine::open(&path, Arc::new(MemoryVault::default()), options()).unwrap();
    assert!(matches!(engine.sync(id, |_| Continue(())), Err(Error::Vault(_))));
    assert_eq!(engine.items(&all(id, Kind::Movie)).unwrap().len(), 4);
    engine.change_xtream(id, &bench.provider.address, USER, PASSWORD).unwrap();
    engine.sync(id, |_| Continue(())).unwrap();
}

#[test]
fn a_vault_that_refuses_adds_nothing() {
    struct Broken;
    impl Vault for Broken {
        fn get(&self, _: &str) -> iptv_core::Result<Option<Vec<u8>>> {
            Ok(None)
        }
        fn set(&self, _: &str, _: &[u8]) -> iptv_core::Result<()> {
            Err(Error::Vault("fermé".into()))
        }
        fn remove(&self, _: &str) -> iptv_core::Result<()> {
            Ok(())
        }
    }
    let provider = Provider::start();
    let folder = tempfile::tempdir().unwrap();
    let engine = Engine::open(folder.path().join("a.db"), Arc::new(Broken), options()).unwrap();
    assert!(matches!(engine.add_xtream("x", &provider.address, USER, PASSWORD), Err(Error::Vault(_))));
    assert!(engine.sources().unwrap().is_empty());
}

#[test]
fn the_catalogue_stays_readable_during_a_synchronisation() {
    let bench = bench();
    let id = bench.source();
    let many: Vec<Value> =
        (0..30_000).map(|n| json!({"stream_id": n, "name": format!("Film {n}"), "category_id": "10"})).collect();
    bench.provider.json("get_vod_streams", json!(many));
    std::thread::scope(|scope| {
        let sync = scope.spawn(|| bench.engine.sync(id, |_| Continue(())));
        while !sync.is_finished() {
            let count = bench.engine.items(&ItemQuery { limit: 5, ..all(id, Kind::Movie) }).unwrap().len();
            assert!(count == 4 || count == 5, "never empty, never half done: {count}");
        }
        assert_eq!(sync.join().unwrap().unwrap().movies, 30_000);
    });
}

#[test]
fn reads_answer_while_a_write_waits_for_the_database() {
    let bench = bench();
    let id = bench.source();
    bench.engine.set_favorite(id, Kind::Movie, "201", true).unwrap();
    // As a catalogue being saved, for as long as the test wants.
    let saving = rusqlite::Connection::open(bench.folder.path().join("iptv.db")).unwrap();
    saving.execute_batch("BEGIN IMMEDIATE; DELETE FROM items").unwrap();
    std::thread::scope(|scope| {
        let (engine, (waits, waiting), (answer, answered)) = (&bench.engine, channel(), channel());
        let write = scope.spawn(move || {
            engine.update_settings(|settings| {
                waits.send(()).unwrap();
                settings.volume = 40.;
            })
        });
        waiting.recv().unwrap();
        scope.spawn(move || {
            assert_eq!(engine.sources().unwrap().len(), 1);
            assert!(!engine.needs_sync(id).unwrap());
            assert!(engine.has_catalog(id).unwrap());
            assert_eq!(engine.categories(id, Kind::Live).unwrap().len(), 2);
            assert_eq!(engine.items(&all(id, Kind::Movie)).unwrap().len(), 4);
            assert_eq!(engine.search(id, "film", &Kind::ALL, 10).unwrap().len(), 0);
            assert_eq!(engine.favorites().unwrap().len(), 1);
            assert!(engine.continue_watching_kept(10).unwrap().is_empty());
            assert!(engine.recent_channels(10).unwrap().is_empty());
            assert_eq!(engine.settings().unwrap().volume, 100.);
            answer.send(()).unwrap();
        });
        // Less than a write waits before it gives up.
        let answered = answered.recv_timeout(Duration::from_secs(5));
        let waited = !write.is_finished();
        saving.execute_batch("ROLLBACK").unwrap();
        assert_eq!(write.join().unwrap().unwrap().volume, 40.);
        assert!(answered.is_ok(), "a read waited for the write");
        assert!(waited, "the write had nothing to wait for");
    });
    assert_eq!(bench.engine.settings().unwrap().volume, 40.);
}

#[test]
fn a_read_sees_the_write_just_made() {
    let bench = bench();
    let id = bench.source();
    let engine = &bench.engine;
    let film = Target::Movie { id: "201".into() };
    for turn in 1..=50 {
        engine.update_settings(|settings| settings.volume = turn as f64).unwrap();
        assert_eq!(engine.settings().unwrap().volume, turn as f64);
        engine.set_favorite(id, Kind::Movie, "201", turn % 2 == 1).unwrap();
        assert_eq!(engine.favorites().unwrap().len(), turn % 2);
        engine.save_progress(id, &film, turn as f64, 1000.).unwrap();
        assert_eq!(engine.resume(id, &film).unwrap().unwrap().position, turn as i64);
    }
}

#[test]
fn the_adult_lock_opens_with_its_code_or_the_password_of_a_source() {
    let bench = bench();
    let engine = &bench.engine;
    bench.source();
    for code in ["", "123", "12345", "12a4", "١٢٣٤"] {
        assert!(matches!(engine.lock_adult(code), Err(Error::InvalidCode)), "{code}");
    }
    assert!(!engine.settings().unwrap().adult_lock);

    assert!(engine.lock_adult(" 2580 ").unwrap().adult_lock);
    assert!(engine.adult_lock_has_code().unwrap());
    for answer in ["", "0000", USER] {
        assert!(matches!(engine.unlock_adult(answer), Err(Error::WrongCode)), "{answer}");
    }
    // No other way in.
    assert!(engine.update_settings(|settings| settings.adult_lock = false).unwrap().adult_lock);
    assert!(!engine.unlock_adult("2580").unwrap().adult_lock);
    assert!(!engine.adult_lock_has_code().unwrap());

    engine.lock_adult("1111").unwrap();
    assert!(matches!(engine.unlock_adult("2580"), Err(Error::WrongCode)), "the code of before");
    assert!(!engine.unlock_adult(PASSWORD).unwrap().adult_lock);
    assert!(!contains(&bench.files(), "1111"));
}

#[test]
fn the_adult_lock_leaves_out_what_the_provider_does_not_name() {
    let bench = bench();
    bench.provider.json(
        "get_vod_streams",
        json!([
            {"stream_id": 1, "name": "Named", "category_ids": [10, 99]},
            {"stream_id": 2, "name": "Unnamed", "category_id": "99"}
        ]),
    );
    let (id, engine) = (bench.source(), &bench.engine);
    let films = || engine.items(&all(id, Kind::Movie)).unwrap();
    engine.set_favorite(id, Kind::Movie, "2", true).unwrap();
    assert_eq!(ids(&films()), ["1", "2"]);
    engine.lock_adult("2580").unwrap();
    assert_eq!(ids(&films()), ["1"]);
    assert!(engine.search(id, "unnamed", &Kind::ALL, 10).unwrap().is_empty());
    assert!(engine.favorites().unwrap().is_empty());
    assert!(matches!(engine.movie(id, "2"), Err(Error::Blocked)));
}

#[test]
fn the_home_page_leaves_out_the_same_as_the_rest() {
    let bench = bench();
    let film = |id: i64, categories: &[i64], added: Option<i64>| json!({"stream_id": id, "name": format!("Film {id}"), "category_ids": categories, "added": added});
    let named = json!([
        {"category_id": "10", "category_name": "Action"}, {"category_id": "11", "category_name": "Films X"},
        {"category_id": "12", "category_name": "Drama"}
    ]);
    let films = vec![
        film(1, &[10], Some(500)),
        film(2, &[11], Some(900)),
        film(3, &[12], Some(500)),
        // The provider does not name its category.
        film(5, &[99], Some(700)),
        film(6, &[10, 12], None),
        film(7, &[12, 11], Some(600)),
        film(8, &[10, 99], Some(400)),
        film(9, &[12], Some(950)),
    ];
    bench.provider.json("get_vod_categories", named.clone());
    bench.provider.json("get_vod_streams", json!(films));
    let other = Provider::start();
    other.json("get_vod_categories", named);
    other.json("get_vod_streams", json!([film(1, &[10], Some(650))]));
    let (first, engine) = (bench.source(), &bench.engine);
    let second = engine.add_xtream("Autre", &other.address, USER, PASSWORD).unwrap().id;
    engine.sync(second, |_| Continue(())).unwrap();

    // Film 1 of the second source is written 0. The last touched comes first.
    let films_touched = [(first, 9), (first, 6), (second, 1), (first, 8), (first, 5), (first, 2), (first, 1)];
    for (source, id) in films_touched.into_iter().rev() {
        let id = id.to_string();
        engine.set_favorite(source, Kind::Movie, &id, true).unwrap();
        engine.save_progress(source, &Target::Movie { id }, 100., 1000.).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    // A series with nothing left to watch does not take the place of a film.
    engine.series(first, "301").unwrap();
    let last = Target::Episode { series_id: "301".into(), id: "501".into() };
    engine.save_progress(first, &last, 1000., 1000.).unwrap();
    for id in ["101", "102", "103"] {
        engine.channel_watched(first, id).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    // Film 9 is dropped by its provider. Channel 103 never was in the catalogue.
    bench.provider.json("get_vod_streams", json!(films[..7]));
    engine.sync(first, |_| Continue(())).unwrap();

    let short = |source: i64, id: &str| if source == second { 0 } else { id.parse::<i64>().unwrap() };
    let shown = |items: Vec<Item>| items.iter().map(|item| short(item.source_id, &item.id)).collect::<Vec<_>>();
    let check = |favorites: &[i64], started: &[i64], added: &[i64], channels: &[i64]| {
        // A shorter answer is the start of the whole one.
        for limit in [0, 1, 2, 3, 20] {
            let first_of = |all: &[i64]| all[..limit.min(all.len())].to_vec();
            assert_eq!(shown(engine.favorites_available(limit).unwrap()), first_of(favorites));
            let kept = engine.continue_watching_kept(limit).unwrap();
            assert_eq!(
                kept.iter().map(|entry| short(entry.source_id, &entry.id)).collect::<Vec<_>>(),
                first_of(started)
            );
            assert_eq!(shown(engine.recently_added(Kind::Movie, limit).unwrap()), first_of(added));
            assert_eq!(shown(engine.recent_channels(limit).unwrap()), first_of(channels));
        }
    };
    let hide = |on: bool| {
        for source in [first, second] {
            engine.hide_category(source, Kind::Movie, "10", on).unwrap();
        }
        engine.hide_category(first, Kind::Live, "2", on).unwrap();
    };
    check(&[6, 0, 8, 5, 2, 1], &[9, 6, 0, 8, 5, 2, 1], &[2, 5, 0, 7, 1, 3, 8], &[102, 101]);
    hide(true);
    check(&[6, 8, 5, 2], &[9, 6, 8, 5, 2], &[2, 5, 7, 3, 8], &[101]);
    engine.lock_adult("2580").unwrap();
    check(&[6, 8], &[6, 8], &[3, 8], &[101]);
    hide(false);
    check(&[6, 0, 8, 1], &[6, 0, 8, 1], &[0, 1, 3, 8], &[102, 101]);
}

#[test]
fn search_finds_what_is_shown_behind_many_matches_left_out() {
    let bench = bench();
    // The best 40 matches are for adults, the next 40 have a hidden category.
    let films: Vec<_> = (1..=100)
        .map(|id| {
            let category = if id <= 40 {
                "11"
            } else if id <= 80 {
                "12"
            } else {
                "10"
            };
            json!({"stream_id": id, "name": format!("Spider {}", "a".repeat(id)), "category_id": category})
        })
        .collect();
    bench.provider.json("get_vod_streams", json!(films));
    let (id, engine) = (bench.source(), &bench.engine);
    let check = |shown: std::ops::RangeInclusive<usize>| {
        let shown: Vec<String> = shown.map(|id| id.to_string()).collect();
        for limit in [0, 1, 3, 15, 90, 200, u64::MAX] {
            let found = engine.search(id, "spider", &[Kind::Movie], limit).unwrap();
            assert_eq!(ids(&found), shown[..shown.len().min(limit as usize)], "{limit}");
        }
    };
    check(1..=100);
    engine.hide_category(id, Kind::Movie, "11", true).unwrap();
    check(41..=100);
    engine.hide_category(id, Kind::Movie, "12", true).unwrap();
    check(81..=100);
    engine.hide_category(id, Kind::Movie, "11", false).unwrap();
    engine.lock_adult("2580").unwrap();
    check(81..=100);
}

#[test]
fn an_image_tells_as_soon_as_its_host_answers() {
    let bench = bench();
    bench.provider.set("/poster.png", Reply::Raw(200, "pixels".into()));
    for (path, expected) in [("poster.png", Some(b"pixels".to_vec())), ("nothing.png", None)] {
        let mut answered = false;
        let image = bench.engine.image(&format!("{}/{path}", bench.provider.address), || answered = true);
        assert_eq!(image.ok(), expected);
        assert!(answered, "{path}");
    }
    let mut answered = false;
    assert!(bench.engine.image("http://127.0.0.1:1/poster.png", || answered = true).is_err());
    assert!(!answered);
}
