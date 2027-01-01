use super::*;

    #[test]
    fn fts5_search_and_history_persistence() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let test_repo_json = r#"{
          "repoVersion": 1,
          "id": "test-hls-repo",
          "name": "Test HLS Repo",
          "description": "Local unit test repository",
          "items": [
            {
              "id": "bbb-mux-hls",
              "title": "Big Buck Bunny",
              "category": "movies",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls",
              "quality": "1080p",
              "aspectRatio": "16:9"
            }
          ]
        }"#;
        let parsed: PluginRepository = serde_json::from_str(test_repo_json).expect("parse repo");
        db.add_parsed_repository(&parsed, "inline", None, test_repo_json)
            .expect("add test repo");

        let repos = db.list_repositories().expect("list repos");
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].id, "test-hls-repo");
        assert_eq!(repos[0].item_count, 1);

        let search_res = db.query_catalog("Bunny", "all", 50, 0).expect("fts5 search");
        assert_eq!(search_res.items.len(), 1);
        assert_eq!(search_res.items[0].title, "Big Buck Bunny");

        let entry = db
            .record_history_launch(
                "test-hls-repo",
                "bbb-mux-hls",
                None,
                "Big Buck Bunny",
                None,
                "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                StreamType::Hls,
                &QualityBadge::Fhd1080p,
                MediaCategory::Movies,
                None,
                0.0,
            )
            .expect("record launch");
        assert_eq!(entry.title, "Big Buck Bunny");

        db.update_watch_progress("test-hls-repo", "bbb-mux-hls", None, 120.0, 600.0, false)
            .expect("update progress");

        let hist = db.list_history(20).expect("list history");
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].position_secs, 120.0);
        assert!(!hist[0].completed);

        // Removing repo drops catalog cleanly
        db.remove_repo("test-hls-repo").expect("remove repo");
        let after = db.query_catalog("", "all", 50, 0).expect("empty catalog");
        assert!(after.items.is_empty());
    }

    #[test]
    fn validates_series_episodes_and_favorite_toggle() {
        let db = Database::open_in_memory().expect("open db");
        let series_json = r#"{
          "repoVersion": 1,
          "id": "series-test-repo",
          "name": "Series Test",
          "items": [
            {
              "id": "open-series",
              "title": "Open Test Anthology",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "16:9",
              "externalIds": { "tmdbId": 10378 },
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Episode One",
                      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                      "streamType": "hls",
                      "quality": "1080p"
                    }
                  ]
                }
              ]
            }
          ]
        }"#;

        let parsed: PluginRepository =
            serde_json::from_str(series_json).expect("valid series json");
        db.add_parsed_repository(&parsed, "local", None, series_json)
            .expect("add series repo");
        let detail = db
            .get_media_detail("series-test-repo", "open-series")
            .expect("detail");
        assert_eq!(detail.seasons.len(), 1);
        assert_eq!(detail.seasons[0].episodes[0].episode_key, "S01E01");

        let fav = db
            .toggle_favorite("series-test-repo", "open-series")
            .expect("fav on");
        assert!(fav);
        let lib = db.get_library_snapshot().expect("library snapshot");
        assert_eq!(lib.favorites.len(), 1);
    }

    #[test]
    fn preserves_section_metadata_and_sort_order() {
        let db = Database::open_in_memory().expect("open db");
        let curated_json = r#"{
          "repoVersion": 1,
          "id": "curated-sections-repo",
          "name": "Curated Repo",
          "items": [
            {
              "id": "z-first-curated",
              "title": "Zebra Opening Feature",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls",
              "section": "Trending Movies",
              "backdropUrl": "https://example.com/backdrop-z.jpg",
              "rating": "8.6",
              "genres": ["Action", "Thriller"]
            },
            {
              "id": "a-second-curated",
              "title": "Alpha Second Row Item",
              "category": "movies",
              "quality": "4K",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls",
              "section": "Bollywood",
              "rating": "7.9",
              "genres": ["Drama"]
            }
          ]
        }"#;

        let parsed: PluginRepository =
            serde_json::from_str(curated_json).expect("valid curated json");
        db.add_parsed_repository(&parsed, "remote", None, curated_json)
            .expect("add curated repo");

        let catalog = db.query_catalog("", "all", 50, 0).expect("query catalog");
        let curated_items: Vec<&CatalogItem> = catalog
            .items
            .iter()
            .filter(|c| c.plugin_id == "curated-sections-repo")
            .collect();
        assert_eq!(curated_items.len(), 2);
        // Curated row/insertion order preserved over alphabetical order ("Zebra" stays before "Alpha")
        assert_eq!(curated_items[0].item_id, "z-first-curated");
        assert_eq!(curated_items[0].section.as_deref(), Some("Trending Movies"));
        assert_eq!(
            curated_items[0].backdrop_url.as_deref(),
            Some("https://example.com/backdrop-z.jpg")
        );
        assert_eq!(curated_items[0].rating.as_deref(), Some("8.6"));
        assert_eq!(curated_items[0].genres, vec!["Action", "Thriller"]);
        assert_eq!(curated_items[1].item_id, "a-second-curated");
        assert_eq!(curated_items[1].section.as_deref(), Some("Bollywood"));

        // Non-demo repo comes before demo repo in catalog ordering
        assert_eq!(catalog.items[0].plugin_id, "curated-sections-repo");
    }

    #[test]
    fn filters_anime_by_category_or_genre_metadata() {
        let db = Database::open_in_memory().expect("open db");
        let anime_json = r#"{
          "repoVersion": 1,
          "id": "anime-filter-repo",
          "name": "Anime Test",
          "items": [
            {
              "id": "direct-anime",
              "title": "Frieren Journey",
              "category": "anime",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            },
            {
              "id": "series-tagged-anime",
              "title": "Blue Box",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Anime", "Romance"],
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Ep 1",
                      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                      "streamType": "hls"
                    }
                  ]
                }
              ]
            },
            {
              "id": "series-tagged-animation",
              "title": "Attack on Titan",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Animation", "Action", "Adventure"],
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Ep 1",
                      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                      "streamType": "hls"
                    }
                  ]
                }
              ]
            },
            {
              "id": "plain-drama-movie",
              "title": "Midnight Drama",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;

        let parsed: PluginRepository = serde_json::from_str(anime_json).expect("valid anime json");
        db.add_parsed_repository(&parsed, "local", None, anime_json)
            .expect("add anime repo");

        let anime_page = db.query_catalog("", "anime", 50, 0).expect("query anime");
        let ids: Vec<&str> = anime_page.items.iter().map(|i| i.item_id.as_str()).collect();
        assert!(ids.contains(&"direct-anime"));
        assert!(ids.contains(&"series-tagged-anime"));
        assert!(ids.contains(&"series-tagged-animation"));
        assert!(!ids.contains(&"plain-drama-movie"));

        // Confirming an Animation-tagged title is Western (is_anime = false) excludes it
        db.update_media_anime_flag("anime-filter-repo", "series-tagged-animation", false)
            .expect("mark non-anime");
        let after_false = db.query_catalog("", "anime", 50, 0).expect("query anime after false");
        let ids_after_false: Vec<&str> = after_false.items.iter().map(|i| i.item_id.as_str()).collect();
        assert!(!ids_after_false.contains(&"series-tagged-animation"));

        // Confirming it via imdb_id as anime (is_anime = true) brings it back
        db.update_media_enrichment("anime-filter-repo", "series-tagged-animation", &[], Some("tt2560140"))
            .expect("set imdb id");
        db.update_anime_flag_by_imdb("tt2560140", true)
            .expect("mark anime by imdb");
        let after_true = db.query_catalog("", "anime", 50, 0).expect("query anime after true");
        let ids_after_true: Vec<&str> = after_true.items.iter().map(|i| i.item_id.as_str()).collect();
        assert!(ids_after_true.contains(&"series-tagged-animation"));
    }

    #[test]
    fn persists_and_merges_audio_languages_across_repo_refresh() {
        let db = Database::open_in_memory().expect("open db");
        let repo_json = r#"{
          "repoVersion": 1,
          "id": "audio-test-repo",
          "name": "Audio Repo",
          "items": [
            {
              "id": "k-show-1",
              "title": "Tantara",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "audioLanguages": ["Korean"],
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Ep 1",
                      "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                      "streamType": "hls"
                    }
                  ]
                }
              ]
            }
          ]
        }"#;

        let parsed: PluginRepository = serde_json::from_str(repo_json).expect("valid repo json");
        db.add_parsed_repository(&parsed, "local", None, repo_json)
            .expect("add audio repo");

        let merged = db
            .update_media_audio_languages(
                "audio-test-repo",
                "k-show-1",
                &["korean".to_string(), "Hindi".to_string()],
            )
            .expect("merge audio languages");
        assert_eq!(merged, vec!["Korean", "Hindi"]);

        // Simulate repository refresh where manifest only includes Korean
        db.refresh_parsed_repository_with_options(
            "audio-test-repo",
            &parsed,
            "local",
            None,
            repo_json,
            true,
        )
        .expect("refresh repo preserves learned languages");

        let detail = db
            .get_media_detail("audio-test-repo", "k-show-1")
            .expect("load refreshed detail");
        assert_eq!(detail.item.audio_languages, vec!["Korean", "Hindi"]);
    }

    #[test]
    fn partial_refresh_merges_items_genres_languages_and_preserves_favorites() {
        let db = Database::open_in_memory().expect("open db");
        let initial_json = r#"{
          "repoVersion": 1,
          "id": "partial-sync-repo",
          "name": "Partial Sync Repo",
          "items": [
            {
              "id": "item-1",
              "title": "First Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            },
            {
              "id": "item-2",
              "title": "Second Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Action"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let initial_repo: PluginRepository = serde_json::from_str(initial_json).unwrap();
        db.add_parsed_repository(&initial_repo, "stremio", None, initial_json)
            .unwrap();
        assert!(db.toggle_favorite("partial-sync-repo", "item-1").unwrap());
        db.update_media_enrichment(
            "partial-sync-repo",
            "item-1",
            &["Hindi".to_string()],
            Some("tt1234567"),
        )
        .unwrap();

        // Simulate partial refresh where only item-1 returned with a newly seen genre
        let partial_json = r#"{
          "repoVersion": 1,
          "id": "partial-sync-repo",
          "name": "Partial Sync Repo",
          "items": [
            {
              "id": "item-1",
              "title": "First Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Thriller"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let partial_repo: PluginRepository = serde_json::from_str(partial_json).unwrap();
        db.refresh_parsed_repository_with_options(
            "partial-sync-repo",
            &partial_repo,
            "stremio",
            None,
            partial_json,
            false,
        )
        .unwrap();

        let item1 = db.get_media_detail("partial-sync-repo", "item-1").unwrap().item;
        assert!(item1.is_favorite);
        assert_eq!(item1.external_ids.imdb_id.as_deref(), Some("tt1234567"));
        assert_eq!(item1.audio_languages, vec!["Hindi"]);
        assert_eq!(item1.genres, vec!["Drama", "Thriller"]);

        // Second item missed in partial fetch is still retained
        let item2 = db.get_media_detail("partial-sync-repo", "item-2").unwrap().item;
        assert_eq!(item2.title, "Second Title");
    }

    #[test]
    fn full_refresh_preserves_favorites_and_learned_enrichment() {
        let db = Database::open_in_memory().expect("open db");
        let initial_json = r#"{
          "repoVersion": 1,
          "id": "full-sync-repo",
          "name": "Full Sync Repo",
          "items": [
            {
              "id": "keep-item",
              "title": "Keep Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            },
            {
              "id": "remove-item",
              "title": "Removed Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let initial_repo: PluginRepository = serde_json::from_str(initial_json).unwrap();
        db.add_parsed_repository(&initial_repo, "stremio", None, initial_json)
            .unwrap();
        assert!(db.toggle_favorite("full-sync-repo", "keep-item").unwrap());
        db.update_media_enrichment(
            "full-sync-repo",
            "keep-item",
            &["English".to_string()],
            Some("tt7654321"),
        )
        .unwrap();

        let next_json = r#"{
          "repoVersion": 1,
          "id": "full-sync-repo",
          "name": "Full Sync Repo",
          "items": [
            {
              "id": "keep-item",
              "title": "Keep Title",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "genres": ["Drama", "Action"],
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let next_repo: PluginRepository = serde_json::from_str(next_json).unwrap();
        db.refresh_parsed_repository_with_options(
            "full-sync-repo",
            &next_repo,
            "stremio",
            None,
            next_json,
            true,
        )
        .unwrap();

        let kept = db.get_media_detail("full-sync-repo", "keep-item").unwrap().item;
        assert!(kept.is_favorite);
        assert_eq!(kept.external_ids.imdb_id.as_deref(), Some("tt7654321"));
        assert_eq!(kept.audio_languages, vec!["English"]);
        assert_eq!(kept.genres, vec!["Drama", "Action"]);

        assert!(db.get_media_detail("full-sync-repo", "remove-item").is_err());
    }

    #[test]
    fn persists_and_updates_stremio_type_across_queries_and_refreshes() {
        let db = Database::open_in_memory().expect("open db");
        let initial_json = r#"{
          "repoVersion": 1,
          "id": "stremio-other-repo",
          "name": "Bridge Repo",
          "items": [
            {
              "id": "gotaku:one-piece",
              "title": "ONE PIECE",
              "category": "movies",
              "quality": "HLS",
              "aspectRatio": "2:3",
              "stremioType": "other"
            },
            {
              "id": "gotaku:legacy",
              "title": "Legacy Item",
              "category": "movies",
              "quality": "HLS",
              "aspectRatio": "2:3"
            }
          ]
        }"#;
        let initial_repo: PluginRepository = serde_json::from_str(initial_json).unwrap();
        db.add_parsed_repository(&initial_repo, "stremio", None, initial_json)
            .unwrap();

        let catalog = db.query_catalog("", "all", 50, 0).unwrap();
        let op = catalog
            .items
            .iter()
            .find(|i| i.item_id == "gotaku:one-piece")
            .unwrap();
        assert_eq!(op.stremio_type.as_deref(), Some("other"));

        db.update_media_stremio_type("stremio-other-repo", "gotaku:legacy", "other")
            .unwrap();
        let updated = db
            .get_media_detail("stremio-other-repo", "gotaku:legacy")
            .unwrap()
            .item;
        assert_eq!(updated.stremio_type.as_deref(), Some("other"));

        // Refresh without stremioType in JSON preserves previously learned stremio_type
        let next_json = r#"{
          "repoVersion": 1,
          "id": "stremio-other-repo",
          "name": "Bridge Repo",
          "items": [
            {
              "id": "gotaku:legacy",
              "title": "Legacy Item",
              "category": "movies",
              "quality": "HLS",
              "aspectRatio": "2:3"
            }
          ]
        }"#;
        let next_repo: PluginRepository = serde_json::from_str(next_json).unwrap();
        db.refresh_parsed_repository_with_options(
            "stremio-other-repo",
            &next_repo,
            "stremio",
            None,
            next_json,
            true,
        )
        .unwrap();
        let preserved = db
            .get_media_detail("stremio-other-repo", "gotaku:legacy")
            .unwrap()
            .item;
        assert_eq!(preserved.stremio_type.as_deref(), Some("other"));
    }

    #[test]
    fn tracks_episode_progress_marks_complete_at_85_pct_and_preserves_on_rewatch() {
        let db = Database::open_in_memory().expect("open db");
        let ep_key = Some("S01E05");

        // Launch episode 5 cleanly from start
        let launched = db
            .record_history_launch(
                "winstream-demo",
                "sintel",
                ep_key,
                "Sintel",
                Some("Episode 5"),
                "https://bitdash-a.akamaihd.net/content/sintel/hls/playlist.m3u8",
                StreamType::Hls,
                &QualityBadge::Fhd1080p,
                MediaCategory::Series,
                None,
                0.0,
            )
            .expect("record ep 5 launch");
        assert!(!launched.completed);

        // Partial watch (50% of 1000s -> not completed)
        db.update_watch_progress("winstream-demo", "sintel", ep_key, 500.0, 1000.0, false)
            .expect("update partial ep 5");
        let map_partial = db
            .get_episode_progress_map("winstream-demo", "sintel")
            .expect("episode map");
        assert_eq!(map_partial.get("S01E05"), Some(&(500.0, 1000.0, false)));

        // > 85% watched -> marked completed
        db.update_watch_progress("winstream-demo", "sintel", ep_key, 860.0, 1000.0, true)
            .expect("mark completed >= 85%");
        let map_complete = db
            .get_episode_progress_map("winstream-demo", "sintel")
            .expect("episode map completed");
        assert_eq!(map_complete.get("S01E05"), Some(&(860.0, 1000.0, true)));

        // Rewatching from beginning resets resume position to 0.0 while keeping completed status
        let rewatch = db
            .record_history_launch(
                "winstream-demo",
                "sintel",
                ep_key,
                "Sintel",
                Some("Episode 5"),
                "https://bitdash-a.akamaihd.net/content/sintel/hls/playlist.m3u8",
                StreamType::Hls,
                &QualityBadge::Fhd1080p,
                MediaCategory::Series,
                None,
                0.0,
            )
            .expect("record ep 5 rewatch");
        assert!(rewatch.completed);
        assert_eq!(rewatch.position_secs, 0.0);
    }

    #[test]
    fn empty_refresh_respects_prune_missing_flag() {
        let db = Database::open_in_memory().expect("open db");
        let initial_json = r#"{
          "repoVersion": 1,
          "id": "empty-prune-repo",
          "name": "Empty Prune Repo",
          "items": [
            {
              "id": "stale-1",
              "title": "Stale Title",
              "category": "movies",
              "quality": "HLS",
              "aspectRatio": "2:3"
            }
          ]
        }"#;
        let initial_repo: PluginRepository = serde_json::from_str(initial_json).unwrap();
        db.add_parsed_repository(&initial_repo, "stremio", None, initial_json)
            .unwrap();
        assert_eq!(db.query_catalog("", "all", 50, 0).unwrap().items.len(), 1);

        let empty_json = r#"{
          "repoVersion": 1,
          "id": "empty-prune-repo",
          "name": "Empty Prune Repo",
          "items": []
        }"#;
        let empty_repo: PluginRepository = serde_json::from_str(empty_json).unwrap();

        // With prune_missing = false (e.g. transient catalog outage), stale items stay
        db.refresh_parsed_repository_with_options(
            "empty-prune-repo",
            &empty_repo,
            "stremio",
            None,
            empty_json,
            false,
        )
        .unwrap();
        assert_eq!(db.query_catalog("", "all", 50, 0).unwrap().items.len(), 1);

        // With prune_missing = true (e.g. manifest declares 0 catalogs), stale items clear
        let refreshed = db
            .refresh_parsed_repository_with_options(
                "empty-prune-repo",
                &empty_repo,
                "stremio",
                None,
                empty_json,
                true,
            )
            .unwrap();
        assert_eq!(refreshed.item_count, 0);
        assert!(db.query_catalog("", "all", 50, 0).unwrap().items.is_empty());
    }

    #[test]
    fn bulk_progress_sources_and_indexed_simkl_matching_work_without_deleted_rows() {
        let db = Database::open_in_memory().expect("open db");
        let repo_json = r#"{
          "repoVersion": 1,
          "id": "bulk-opt-repo",
          "name": "Bulk Opt Repo",
          "items": [
            {
              "id": "show-1",
              "title": "Dune Prophecy",
              "category": "series",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "year": 2024,
              "externalIds": { "imdbId": "tt10466872" },
              "sources": [
                {
                  "label": "Root Fallback",
                  "url": "https://cdn.example.com/root.m3u8",
                  "streamType": "hls",
                  "quality": "1080p"
                }
              ],
              "seasons": [
                {
                  "seasonNumber": 1,
                  "episodes": [
                    {
                      "episodeNumber": 1,
                      "title": "Episode 1",
                      "streamUrl": "https://cdn.example.com/s1e1.m3u8",
                      "streamType": "hls",
                      "quality": "1080p"
                    },
                    {
                      "episodeNumber": 2,
                      "title": "Episode 2",
                      "streamUrl": "https://cdn.example.com/s1e2.m3u8",
                      "streamType": "hls",
                      "quality": "720p"
                    }
                  ]
                }
              ]
            },
            {
              "id": "movie-1",
              "title": "Interstellar",
              "category": "movies",
              "quality": "4K",
              "aspectRatio": "2:3",
              "year": 2014,
              "streamUrl": "https://cdn.example.com/interstellar.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let parsed: PluginRepository = serde_json::from_str(repo_json).expect("parse repo");
        db.add_parsed_repository(&parsed, "local", None, repo_json)
            .expect("add repo");

        let e1 = db
            .record_history_launch(
                "bulk-opt-repo",
                "show-1",
                Some("S01E01"),
                "Dune Prophecy",
                Some("Episode 1"),
                "https://cdn.example.com/s1e1.m3u8",
                StreamType::Hls,
                &QualityBadge::Fhd1080p,
                MediaCategory::Series,
                None,
                120.0,
            )
            .expect("record e1");
        db.update_watch_progress("bulk-opt-repo", "show-1", Some("S01E01"), 240.0, 3000.0, false)
            .expect("update e1");

        // Record then soft-delete movie history so bulk query must ignore it
        let m1 = db
            .record_history_launch(
                "bulk-opt-repo",
                "movie-1",
                None,
                "Interstellar",
                None,
                "https://cdn.example.com/interstellar.m3u8",
                StreamType::Hls,
                &QualityBadge::Uhd4k,
                MediaCategory::Movies,
                None,
                60.0,
            )
            .expect("record m1");
        db.remove_history_entry(&m1.id).expect("soft delete m1");

        let page = db.query_catalog("", "all", 50, 0).expect("query catalog");
        let show = page.items.iter().find(|i| i.item_id == "show-1").unwrap();
        assert_eq!(show.progress_secs, Some(240.0));
        assert_eq!(show.episode_key.as_deref(), Some("S01E01"));

        let movie = page.items.iter().find(|i| i.item_id == "movie-1").unwrap();
        assert!(movie.progress_secs.is_none(), "soft-deleted history must not appear on catalog item");

        // Detail returns root source + partitioned episode sources + progress
        let detail = db.get_media_detail("bulk-opt-repo", "show-1").expect("detail");
        assert_eq!(detail.sources.len(), 1);
        assert_eq!(detail.seasons[0].episodes[0].sources[0].url, "https://cdn.example.com/s1e1.m3u8");
        assert_eq!(detail.seasons[0].episodes[0].position_secs, 240.0);
        assert_eq!(detail.seasons[0].episodes[1].sources[0].url, "https://cdn.example.com/s1e2.m3u8");
        assert_eq!(detail.seasons[0].episodes[1].position_secs, 0.0);
        let _ = e1;

        // Indexed Simkl lookup matches by imdb_id and normalized title + ±1 year tolerance
        db.replace_simkl_items(&[
            SimklListItem {
                simkl_id: 901,
                media_type: "shows".to_string(),
                status: SimklStatus::Watching,
                title: "Different Title".to_string(),
                year: Some(2024),
                poster_url: None,
                imdb_id: Some("tt10466872".to_string()),
                tmdb_id: None,
                mal_id: None,
                watched_episodes: 1,
                total_episodes: Some(6),
                updated_at: None,
                matched_item: None,
            },
            SimklListItem {
                simkl_id: 902,
                media_type: "movies".to_string(),
                status: SimklStatus::Completed,
                title: "Interstellar!".to_string(),
                year: Some(2015),
                poster_url: None,
                imdb_id: None,
                tmdb_id: None,
                mal_id: None,
                watched_episodes: 1,
                total_episodes: Some(1),
                updated_at: None,
                matched_item: None,
            },
        ], true)
        .expect("seed simkl items");
        let lib = db.get_library_snapshot().expect("library snapshot");
        let by_imdb = lib.simkl_items.iter().find(|s| s.simkl_id == 901).unwrap();
        assert_eq!(by_imdb.matched_item.as_ref().map(|m| m.item_id.as_str()), Some("show-1"));
        let by_title = lib.simkl_items.iter().find(|s| s.simkl_id == 902).unwrap();
        assert_eq!(by_title.matched_item.as_ref().map(|m| m.item_id.as_str()), Some("movie-1"));
    }

    #[test]
    fn search_cache_items_are_openable_hidden_from_home_and_preserve_existing_section() {
        let db = Database::open_in_memory().expect("db");
        let repo_json = r#"{
            "repoVersion": 1,
            "id": "stremio-com-linvo-cinemeta",
            "name": "Cinemeta",
            "items": [
                {
                    "id": "tt1375666",
                    "title": "Inception",
                    "category": "movies",
                    "quality": "HLS",
                    "aspectRatio": "2:3",
                    "section": "Popular Movies",
                    "stremioType": "movie"
                }
            ]
        }"#;
        let repo: PluginRepository = serde_json::from_str(repo_json).expect("repo");
        db.add_parsed_repository(&repo, "stremio", Some("https://v3-cinemeta.strem.io/manifest.json".to_string()), repo_json)
            .expect("seed");

        let incoming = vec![
            (
                "stremio-com-linvo-cinemeta".to_string(),
                "Cinemeta".to_string(),
                MediaItem {
                    id: "tt0119643".to_string(),
                    title: "Meet Joe Black".to_string(),
                    category: MediaCategory::Movies,
                    stream_url: None,
                    stream_type: Some(StreamType::Hls),
                    quality: QualityBadge::Hls,
                    sources: None,
                    seasons: None,
                    poster_url: Some("https://images.example/mjb.jpg".to_string()),
                    aspect_ratio: AspectRatio::Poster,
                    description: Some("Death takes a holiday.".to_string()),
                    year: Some(1998),
                    duration_label: None,
                    external_ids: Some(ExternalIds {
                        imdb_id: Some("tt0119643".to_string()),
                        tmdb_id: Some(297),
                        ..Default::default()
                    }),
                    section: Some(SEARCH_CACHE_SECTION.to_string()),
                    backdrop_url: None,
                    rating: Some("7.2".to_string()),
                    genres: vec!["Drama".to_string()],
                    audio_languages: Vec::new(),
                    stremio_type: Some("movie".to_string()),
                },
            ),
            (
                "stremio-com-linvo-cinemeta".to_string(),
                "Cinemeta".to_string(),
                MediaItem {
                    id: "tt1375666".to_string(),
                    title: "Inception".to_string(),
                    category: MediaCategory::Movies,
                    stream_url: None,
                    stream_type: Some(StreamType::Hls),
                    quality: QualityBadge::Hls,
                    sources: None,
                    seasons: None,
                    poster_url: Some("https://images.example/inc.jpg".to_string()),
                    aspect_ratio: AspectRatio::Poster,
                    description: None,
                    year: Some(2010),
                    duration_label: None,
                    external_ids: None,
                    section: Some(SEARCH_CACHE_SECTION.to_string()),
                    backdrop_url: None,
                    rating: None,
                    genres: Vec::new(),
                    audio_languages: Vec::new(),
                    stremio_type: Some("movie".to_string()),
                },
            ),
        ];

        let cards = db.upsert_search_catalog_items(&incoming).expect("upsert");
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].item_id, "tt0119643");

        // Openable directly in detail drawer
        let detail = db
            .get_media_detail("stremio-com-linvo-cinemeta", "tt0119643")
            .expect("detail");
        assert_eq!(detail.item.title, "Meet Joe Black");
        assert_eq!(detail.item.external_ids.tmdb_id, Some(297));

        // Hidden from empty-query Home/Browse catalog
        let home = db.query_catalog("", "all", 50, 0).expect("home");
        assert_eq!(home.total, 1);
        assert_eq!(home.items[0].item_id, "tt1375666");
        // Existing Home section preserved on conflict
        assert_eq!(home.items[0].section.as_deref(), Some("Popular Movies"));
    }

    #[test]
    fn persists_updates_and_clears_nuvio_plugin_health() {
        let db = Database::open_in_memory().expect("db");
        assert!(db.load_nuvio_plugin_health().expect("load").is_empty());

        db.upsert_nuvio_plugin_health("nuvio-4khdhub", 2, 0, 2, Some("working"))
            .expect("upsert 1");
        db.upsert_nuvio_plugin_health("nuvio-desiflix", 0, 3, 3, Some("blocked"))
            .expect("upsert 2");

        let map = db.load_nuvio_plugin_health().expect("load after upsert");
        assert_eq!(map.len(), 2);
        let hub = map.get("nuvio-4khdhub").expect("4khdhub");
        assert_eq!(hub.successes, 2);
        assert_eq!(hub.consecutive_failures, 0);
        assert_eq!(hub.attempts, 2);
        assert_eq!(hub.last_status.as_deref(), Some("working"));
        assert!(hub.updated_at > 0);

        let df = map.get("nuvio-desiflix").expect("desiflix");
        assert_eq!(df.consecutive_failures, 3);
        assert_eq!(df.last_status.as_deref(), Some("blocked"));

        db.delete_nuvio_plugin_health("nuvio-desiflix")
            .expect("delete one");
        let after_del = db.load_nuvio_plugin_health().expect("load after del");
        assert_eq!(after_del.len(), 1);
        assert!(after_del.contains_key("nuvio-4khdhub"));

        db.clear_all_nuvio_plugin_health().expect("clear all");
        assert!(db.load_nuvio_plugin_health().expect("load empty").is_empty());
    }

    #[test]
    fn prunes_unreferenced_search_cache_while_preserving_favorites_and_history() {
        let db = Database::open_in_memory().expect("db");
        let repo_json = r#"{
          "repoVersion": 1,
          "id": "cache-test-repo",
          "name": "Cache Test Repo",
          "items": [
            {
              "id": "home-item",
              "title": "Home Item",
              "category": "movies",
              "quality": "1080p",
              "aspectRatio": "2:3",
              "section": "Popular Movies",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls"
            }
          ]
        }"#;
        let repo: PluginRepository = serde_json::from_str(repo_json).expect("parse repo");
        db.add_parsed_repository(&repo, "stremio", None, repo_json)
            .expect("add repo");

        let mk_search_item = |id: &str, title: &str| MediaItem {
            id: id.to_string(),
            title: title.to_string(),
            category: MediaCategory::Movies,
            stream_url: None,
            stream_type: Some(StreamType::Hls),
            quality: QualityBadge::Fhd1080p,
            sources: None,
            seasons: None,
            poster_url: None,
            aspect_ratio: AspectRatio::Poster,
            description: None,
            year: Some(2024),
            duration_label: None,
            external_ids: None,
            section: None,
            backdrop_url: None,
            rating: None,
            genres: Vec::new(),
            audio_languages: Vec::new(),
            stremio_type: Some("movie".to_string()),
        };

        let entries = vec![
            ("cache-test-repo".to_string(), "Cache Test Repo".to_string(), mk_search_item("s1", "Search 1")),
            ("cache-test-repo".to_string(), "Cache Test Repo".to_string(), mk_search_item("s2", "Search 2")),
            ("cache-test-repo".to_string(), "Cache Test Repo".to_string(), mk_search_item("s3", "Search 3")),
            ("cache-test-repo".to_string(), "Cache Test Repo".to_string(), mk_search_item("s4", "Search 4")),
        ];
        db.upsert_search_catalog_items(&entries).expect("upsert search");

        // Favorite s1 and add watch history for s2
        assert!(db.toggle_favorite("cache-test-repo", "s1").expect("fav s1"));
        db.record_history_launch(
            "cache-test-repo",
            "s2",
            None,
            "Search 2",
            None,
            "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
            StreamType::Hls,
            &QualityBadge::Fhd1080p,
            MediaCategory::Movies,
            None,
            30.0,
        )
        .expect("history s2");

        // Keep only 1 unreferenced search cache row (s4 kept, s3 pruned; s1 & s2 protected)
        let pruned = db.prune_search_cache(1).expect("prune 1");
        assert_eq!(pruned, 1);
        assert!(db.get_media_detail("cache-test-repo", "s1").is_ok());
        assert!(db.get_media_detail("cache-test-repo", "s2").is_ok());
        assert!(db.get_media_detail("cache-test-repo", "s4").is_ok());
        assert!(db.get_media_detail("cache-test-repo", "s3").is_err());

        // Clear all transient caches -> removes s4 + external_id_cache, keeps home-item, s1, s2
        db.set_external_cache("meta:movie:test:0", "{}", 1000)
            .expect("set ext cache");
        let cleared = db.clear_transient_caches().expect("clear transient");
        assert_eq!(cleared, 2);
        assert!(db.get_media_detail("cache-test-repo", "home-item").is_ok());
        assert!(db.get_media_detail("cache-test-repo", "s1").is_ok());
        assert!(db.get_media_detail("cache-test-repo", "s2").is_ok());
        assert!(db.get_media_detail("cache-test-repo", "s4").is_err());
    }

    #[test]
    fn settings_round_trip_clamps_manual_skip_secs() {
        let db = Database::open_in_memory().expect("db");
        let defaults = db.get_settings().expect("defaults");
        assert_eq!(defaults.manual_skip_secs, 85);

        let updated = db
            .update_settings(AppSettingsPatch {
                manual_skip_secs: Some(90),
                ..Default::default()
            })
            .expect("set 90");
        assert_eq!(updated.manual_skip_secs, 90);

        let clamped_low = db
            .update_settings(AppSettingsPatch {
                manual_skip_secs: Some(3),
                ..Default::default()
            })
            .expect("clamp low");
        assert_eq!(clamped_low.manual_skip_secs, 15);

        let clamped_high = db
            .update_settings(AppSettingsPatch {
                manual_skip_secs: Some(999),
                ..Default::default()
            })
            .expect("clamp high");
        assert_eq!(clamped_high.manual_skip_secs, 300);
    }
