    use super::*;
    use crate::providers::config::{default_providers_config, validate_providers_config, ProvidersConfigFile};

    #[test]
    fn computes_hmac_md5_hex_and_sha256_base64() {
        let md5_hex = compute_signature("hmac-md5", "hex", "secret", "GET:/api/search:1700").unwrap();
        assert_eq!(md5_hex.len(), 32);
        assert!(md5_hex.chars().all(|c| c.is_ascii_hexdigit()));

        let sha_b64 = compute_signature("hmac-sha256", "base64", "secret", "POST:/api/search:1700:{}").unwrap();
        assert!(!sha_b64.is_empty());
        assert!(base64::engine::general_purpose::STANDARD.decode(&sha_b64).is_ok());

        assert!(compute_signature("hmac-sha1", "hex", "secret", "x").is_err());
    }

    #[test]
    fn extracts_nested_dot_paths_safely() {
        let doc: Value = serde_json::json!({
            "data": {
                "items": [
                    { "id": 42, "meta": { "title": "Sample" } }
                ]
            }
        });
        assert_eq!(extract_string(&doc, "data.items.0.id").as_deref(), Some("42"));
        assert_eq!(
            extract_string(&doc, "data.items.0.meta.title").as_deref(),
            Some("Sample")
        );
        assert_eq!(extract_string(&doc, "data.missing.path"), None);
    }

    #[test]
    fn endpoint_spec_supports_get_shorthand_and_post_body_template() {
        let get_ep: EndpointSpec = serde_json::from_str(r#""/api/detail?id={id}""#).unwrap();
        assert_eq!(get_ep.path(), "/api/detail?id={id}");
        assert_eq!(get_ep.method(), "GET");
        assert_eq!(get_ep.body_template(), None);

        let post_ep: EndpointSpec = serde_json::from_str(
            r#"{"path":"/api/search","method":"POST","body_template":"{\"q\":\"{query}\"}"}"#,
        )
        .unwrap();
        assert_eq!(post_ep.path(), "/api/search");
        assert_eq!(post_ep.method(), "POST");
        assert_eq!(post_ep.body_template(), Some(r#"{"q":"{query}"}"#));
    }

    #[test]
    fn default_providers_config_validates_and_round_trips() {
        let cfg = default_providers_config();
        validate_providers_config(&cfg).unwrap();
        let raw = serde_json::to_string_pretty(&cfg).unwrap();
        let parsed: ProvidersConfigFile = serde_json::from_str(&raw).unwrap();
        validate_providers_config(&parsed).unwrap();
        assert!(!parsed.providers.is_empty());
    }

    #[test]
    fn parses_bundled_providers_json_only_when_valid() {
        use crate::providers::config::parse_bundled_providers_config;

        assert!(parse_bundled_providers_config("").is_none());
        assert!(parse_bundled_providers_config("   ").is_none());
        assert!(parse_bundled_providers_config("{invalid json").is_none());
        assert!(parse_bundled_providers_config(r#"{"version":1,"providers":[]}"#).is_none());

        let valid = r#"{
            "version": 1,
            "providers": [
                {
                    "id": "bundled-test",
                    "name": "Bundled Test",
                    "enabled": true,
                    "kind": "json_rest",
                    "hosts": ["https://api.example.com"],
                    "endpoints": {
                        "search": "/search?q={query}",
                        "details": "/detail/{id}",
                        "streams": "/streams/{id}"
                    }
                }
            ]
        }"#;
        let parsed = parse_bundled_providers_config(valid).expect("valid bundled config");
        assert_eq!(parsed.providers.len(), 1);
        assert_eq!(parsed.providers[0].id, "bundled-test");
    }

    #[test]
    fn rejects_unwrapped_or_unknown_fields_in_providers_config() {
        let unwrapped = r#"{"id":"x","name":"X","kind":"json_rest","hosts":["https://example.com"]}"#;
        assert!(serde_json::from_str::<ProvidersConfigFile>(unwrapped).is_err());

        let unknown_key = r#"{"version":1,"providers":[],"extra":true}"#;
        assert!(serde_json::from_str::<ProvidersConfigFile>(unknown_key).is_err());

        let missing_providers = r#"{"version":1}"#;
        assert!(serde_json::from_str::<ProvidersConfigFile>(missing_providers).is_err());
    }

    #[test]
    fn truncates_http_error_body_cleanly() {
        assert_eq!(
            truncate_error_body("  bad\n\trequest  body ", 200),
            "bad request body"
        );
        let long = "a".repeat(250);
        let truncated = truncate_error_body(&long, 200);
        assert!(truncated.ends_with("..."));
        assert_eq!(truncated.chars().count(), 203);
    }

    #[test]
    fn renders_dynamic_header_templates_including_reversed_md5() {
        let ts_secs = "1734740000";
        let ts_ms = "1734740000123";
        let expected_md5 = hex::encode(Md5::digest(ts_ms.as_bytes()));
        let expected_rev_md5 = hex::encode(Md5::digest(b"3210000474371"));

        let rendered = render_dynamic_header_value(
            "{timestamp_ms},{md5_reversed_timestamp}",
            ts_secs,
            ts_ms,
            None,
        );
        assert_eq!(rendered, format!("{ts_ms},{expected_rev_md5}"));

        let rendered_both = render_dynamic_header_value(
            "{timestamp}:{md5_timestamp}",
            ts_secs,
            ts_ms,
            None,
        );
        assert_eq!(rendered_both, format!("{ts_secs}:{expected_md5}"));
    }

    #[test]
    fn validates_and_deserializes_auth_config_in_providers_json() {
        let valid_json = r#"{
            "version": 1,
            "providers": [
                {
                    "id": "demo-auth",
                    "name": "Demo Auth API",
                    "enabled": true,
                    "kind": "json_rest",
                    "hosts": ["https://api.example.com"],
                    "endpoints": {
                        "search": "/api/search?q={query}",
                        "details": "/api/detail?id={id}",
                        "streams": "/api/play?id={id}"
                    },
                    "headers": {
                        "X-Client-Token": "{timestamp_ms},{md5_reversed_timestamp}"
                    },
                    "auth": {
                        "method": "POST",
                        "path": "/api/v1/guest-login",
                        "body_template": "{}",
                        "token_json_path": "data.token",
                        "inject_header": "Authorization",
                        "token_prefix": "Bearer ",
                        "ttl_seconds": 1800
                    }
                }
            ]
        }"#;
        let parsed: ProvidersConfigFile = serde_json::from_str(valid_json).unwrap();
        validate_providers_config(&parsed).unwrap();
        let auth = parsed.providers[0].auth.as_ref().unwrap();
        assert_eq!(auth.token_json_path, "data.token");
        assert_eq!(auth.inject_header, "Authorization");
        assert_eq!(auth.ttl_seconds, Some(1800));

        let bad_method = valid_json.replace(r#""method": "POST""#, r#""method": "DELETE""#);
        let parsed_bad: ProvidersConfigFile = serde_json::from_str(&bad_method).unwrap();
        assert!(validate_providers_config(&parsed_bad).is_err());

        let unknown_auth_field = valid_json.replace(r#""ttl_seconds": 1800"#, r#""ttl_seconds": 1800, "extra": 1"#);
        assert!(serde_json::from_str::<ProvidersConfigFile>(&unknown_auth_field).is_err());
    }

    #[test]
    fn decodes_base64_and_utf8_signing_keys() {
        assert_eq!(decode_signing_key("hello", None).unwrap(), b"hello");
        assert_eq!(decode_signing_key("hello", Some("utf8")).unwrap(), b"hello");
        assert_eq!(
            decode_signing_key("aGVsbG8=", Some("base64")).unwrap(),
            b"hello"
        );
        assert_eq!(
            decode_signing_key("aGVsbG8", Some("base64")).unwrap(),
            b"hello"
        );
        assert!(decode_signing_key("!!!invalid!!!", Some("base64")).is_err());
    }

    #[test]
    fn builds_canonical_v2_payload_for_get_and_post() {
        let get_payload = build_canonical_v2_payload(
            "get",
            "application/json",
            "",
            "",
            "1734740000123",
            102_400,
            "/api/search",
            "z=last&a=first%20val&m=mid",
        );
        assert_eq!(
            get_payload,
            "GET\napplication/json\n\n\n1734740000123\n\n/api/search?a=first%20val&m=mid&z=last"
        );

        let body = r#"{"keyword":"test"}"#;
        let expected_md5 = hex::encode(Md5::digest(body.as_bytes()));
        let post_payload = build_canonical_v2_payload(
            "post",
            "application/json",
            "application/json",
            body,
            "1734740000456",
            102_400,
            "/api/search",
            "",
        );
        assert_eq!(
            post_payload,
            format!(
                "POST\napplication/json\napplication/json\n{}\n1734740000456\n{}\n/api/search",
                body.len(),
                expected_md5
            )
        );
    }

    #[test]
    fn formats_canonical_v2_signature_header_end_to_end() {
        let key_b64 = base64::engine::general_purpose::STANDARD.encode(b"my-binary-secret");
        let sig_cfg = SigningConfig {
            algorithm: "hmac-md5".to_string(),
            encoding: "base64".to_string(),
            header_name: "X-Tr-Signature".to_string(),
            timestamp_header: None,
            secret_key: key_b64,
            secret_key_encoding: Some("base64".to_string()),
            mode: Some("canonical_v2".to_string()),
            header_format: Some("{timestamp_ms}|2|{signature}".to_string()),
            body_hash_max_bytes: Some(102_400),
            format: String::new(),
        };

        let mut headers = HeaderMap::new();
        headers.insert(
            reqwest::header::ACCEPT,
            HeaderValue::from_static("application/json"),
        );
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );

        let body = r#"{"q":"hi"}"#;
        let ts_secs = "1734740000";
        let ts_ms = "1734740000789";

        apply_signing_headers(
            &mut headers,
            &sig_cfg,
            "POST",
            "/api/find",
            "b=2&a=1",
            body,
            ts_secs,
            ts_ms,
        )
        .unwrap();

        let expected_canonical = build_canonical_v2_payload(
            "POST",
            "application/json",
            "application/json",
            body,
            ts_ms,
            102_400,
            "/api/find",
            "b=2&a=1",
        );
        let expected_sig = compute_signature_with_key_bytes(
            "hmac-md5",
            "base64",
            b"my-binary-secret",
            &expected_canonical,
        )
        .unwrap();

        let got = headers.get("x-tr-signature").unwrap().to_str().unwrap();
        assert_eq!(got, format!("{ts_ms}|2|{expected_sig}"));
    }

    #[test]
    fn resolves_details_root_and_numeric_media_type() {
        let wrapped_subject = serde_json::json!({
            "data": {
                "subject": {
                    "id": "101",
                    "title": "Nested Subject Show",
                    "subjectType": 2
                }
            }
        });
        let fm_auto = FieldMappings {
            media_type: "subjectType".to_string(),
            ..FieldMappings::default()
        };
        let resolved_auto = resolve_details_root(&wrapped_subject, &fm_auto);
        assert_eq!(
            extract_string(resolved_auto, "title").as_deref(),
            Some("Nested Subject Show")
        );
        assert_eq!(
            normalize_media_type(&extract_string(resolved_auto, "subjectType").unwrap()),
            "series"
        );

        let wrapped_data = serde_json::json!({
            "data": {
                "title": "Data Root Movie",
                "type": 1
            }
        });
        let resolved_data = resolve_details_root(&wrapped_data, &FieldMappings::default());
        assert_eq!(
            extract_string(resolved_data, "title").as_deref(),
            Some("Data Root Movie")
        );
        assert_eq!(
            normalize_media_type(&extract_string(resolved_data, "type").unwrap()),
            "movie"
        );

        let custom_root = serde_json::json!({
            "payload": {
                "item": {
                    "title": "Explicit Root",
                    "type": "anime"
                }
            }
        });
        let fm_explicit = FieldMappings {
            details_root: Some("payload.item".to_string()),
            ..FieldMappings::default()
        };
        let resolved_explicit = resolve_details_root(&custom_root, &fm_explicit);
        assert_eq!(
            extract_string(resolved_explicit, "title").as_deref(),
            Some("Explicit Root")
        );
        assert_eq!(
            normalize_media_type(&extract_string(resolved_explicit, "type").unwrap()),
            "anime"
        );
    }

    #[test]
    fn expands_seasons_max_ep_into_episodes() {
        let doc = serde_json::json!({
            "data": {
                "subject": {
                    "title": "Multi Season Show"
                },
                "resource": {
                    "seasons": [
                        { "se": 1, "maxEp": 2 },
                        { "se": 2, "maxEp": 3 }
                    ]
                }
            }
        });
        let fm = FieldMappings {
            seasons_path: Some("data.resource.seasons".to_string()),
            ..FieldMappings::default()
        };
        let details_obj = resolve_details_root(&doc, &fm);
        let eps = expand_seasons_to_episodes(&doc, details_obj, &fm);
        assert_eq!(eps.len(), 5);
        assert_eq!(eps[0].id, "1:1");
        assert_eq!(eps[0].season, 1);
        assert_eq!(eps[0].episode, 1);
        assert_eq!(eps[0].title, "Episode 1");
        assert_eq!(eps[4].id, "2:3");
        assert_eq!(eps[4].season, 2);
        assert_eq!(eps[4].episode, 3);
        assert_eq!(eps[4].title, "Episode 3");
    }

    #[test]
    fn parses_and_renders_stream_season_episode_placeholders() {
        assert_eq!(
            parse_season_episode(Some("2:14")),
            ("2".to_string(), "14".to_string())
        );
        assert_eq!(parse_season_episode(None), ("0".to_string(), "0".to_string()));
        assert_eq!(
            parse_season_episode(Some("")),
            ("0".to_string(), "0".to_string())
        );
        assert_eq!(
            parse_season_episode(Some("7")),
            ("1".to_string(), "7".to_string())
        );

        let (se, ep) = parse_season_episode(Some("3:5"));
        let rendered = ConfigurableJsonProvider::render_template(
            "/api/play-info?subjectId={id}&se={season}&ep={episode}",
            &[("id", "999"), ("season", se.as_str()), ("episode", ep.as_str())],
            true,
        );
        assert_eq!(rendered, "/api/play-info?subjectId=999&se=3&ep=5");

        let (m_se, m_ep) = parse_season_episode(None);
        let rendered_movie = ConfigurableJsonProvider::render_template(
            "/api/play-info?subjectId={id}&se={season}&ep={episode}",
            &[
                ("id", "888"),
                ("season", m_se.as_str()),
                ("episode", m_ep.as_str()),
            ],
            true,
        );
        assert_eq!(rendered_movie, "/api/play-info?subjectId=888&se=0&ep=0");
    }

    #[test]
    fn returns_snippet_error_when_streams_missing_or_empty() {
        let cfg = ProviderConfig {
            id: "test-streams".to_string(),
            name: "Test Streams".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: HashMap::new(),
            field_mappings: FieldMappings {
                streams: "data.streams".to_string(),
                stream_url: "url".to_string(),
                ..FieldMappings::default()
            },
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        };
        let provider = ConfigurableJsonProvider::new(cfg);

        // Missing streams path with >250 char payload is truncated to 250 chars + "..."
        let long_blob = "x".repeat(300);
        let missing = serde_json::json!({ "data": { "otherField": long_blob } });
        let missing_err = provider.parse_streams_response(&missing, None).unwrap_err();
        assert!(missing_err.contains("missing array at 'data.streams'"));
        assert!(missing_err.contains("otherField"));
        let missing_snippet = missing_err.split("Response snippet: ").nth(1).unwrap();
        assert!(missing_snippet.ends_with("..."));
        assert_eq!(missing_snippet.chars().count(), 253);

        // Empty streams array returns 0 items + root snippet error
        let empty = serde_json::json!({ "code": 0, "data": { "streams": [], "note": "empty" } });
        let empty_err = provider
            .parse_streams_response(&empty, Some("GET /api/play?subjectId=123&se=0&ep=0"))
            .unwrap_err();
        assert!(empty_err.contains("[Request: GET /api/play?subjectId=123&se=0&ep=0]"));
        assert!(empty_err.contains("returned 0 items at 'data.streams'"));
        assert!(empty_err.contains("url field 'url'"));
        assert!(empty_err.contains("\"note\":\"empty\""));

        // Mismatched stream_url field returns len + first item snippet truncated to 300 chars
        let long_extra = "y".repeat(350);
        let mismatch = serde_json::json!({
            "data": {
                "streams": [
                    { "playUrl": "https://cdn.example.com/v.m3u8", "zzz": long_extra },
                    { "playUrl": "https://cdn.example.com/v2.m3u8" }
                ]
            }
        });
        let mismatch_err = provider.parse_streams_response(&mismatch, None).unwrap_err();
        assert!(mismatch_err.contains("returned 2 item(s) at 'data.streams' but 0 playable streams"));
        assert!(mismatch_err.contains("url field 'url'"));
        assert!(mismatch_err.contains("playUrl"));
        let first_snippet = mismatch_err.split("First item: ").nth(1).unwrap();
        assert!(first_snippet.ends_with("..."));
        assert_eq!(first_snippet.chars().count(), 303);

        // Valid entry succeeds
        let ok_doc = serde_json::json!({
            "data": {
                "streams": [{ "url": "https://cdn.example.com/v.m3u8", "quality": "1080p" }]
            }
        });
        let sources = provider.parse_streams_response(&ok_doc, None).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].url, "https://cdn.example.com/v.m3u8");
        assert_eq!(sources[0].quality, "1080p");
    }

    #[test]
    fn returns_snippet_error_when_search_missing_or_empty() {
        let cfg = ProviderConfig {
            id: "test-search".to_string(),
            name: "Test Search".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: HashMap::new(),
            field_mappings: FieldMappings {
                search_items: "data.items".to_string(),
                id: "subjectId".to_string(),
                title: "title".to_string(),
                ..FieldMappings::default()
            },
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        };
        let provider = ConfigurableJsonProvider::new(cfg);

        // Missing array path includes HTTP status and 300-char truncated snippet
        let long_blob = "z".repeat(350);
        let missing = serde_json::json!({ "data": { "altList": [], "zzz": long_blob } });
        let missing_err = provider.parse_search_response(200, &missing).unwrap_err();
        assert!(missing_err.contains("HTTP 200"));
        assert!(missing_err.contains("missing array at 'data.items'"));
        assert!(missing_err.contains("altList"));
        let missing_snippet = missing_err.split("Snippet: ").nth(1).unwrap();
        assert!(missing_snippet.ends_with("..."));
        assert_eq!(missing_snippet.chars().count(), 303);

        // Empty array returns HTTP status + 0 items + snippet
        let empty = serde_json::json!({ "code": 0, "data": { "items": [], "msg": "none" } });
        let empty_err = provider.parse_search_response(200, &empty).unwrap_err();
        assert!(empty_err.contains("HTTP 200"));
        assert!(empty_err.contains("returned 0 items at 'data.items'"));
        assert!(empty_err.contains("\"msg\":\"none\""));

        // Non-empty array where id/title don't match returns count + first item snippet
        let mismatch = serde_json::json!({
            "data": {
                "items": [{ "codeId": "123", "name": "Some Movie", "zzz": long_blob }]
            }
        });
        let mismatch_err = provider.parse_search_response(200, &mismatch).unwrap_err();
        assert!(mismatch_err.contains("HTTP 200"));
        assert!(mismatch_err.contains("returned 1 item(s) at 'data.items'"));
        assert!(mismatch_err.contains("0 matched id='subjectId' title='title'"));
        assert!(mismatch_err.contains("codeId"));
        let first_snippet = mismatch_err.split("First item: ").nth(1).unwrap();
        assert!(first_snippet.ends_with("..."));
        assert_eq!(first_snippet.chars().count(), 303);

        // Valid item succeeds
        let ok_doc = serde_json::json!({
            "data": {
                "items": [{ "subjectId": "42", "title": "Working Result", "type": 1 }]
            }
        });
        let items = provider.parse_search_response(200, &ok_doc).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "42");
        assert_eq!(items[0].title, "Working Result");
        assert_eq!(items[0].media_type, "movie");
    }

    #[test]
    fn supports_endpoint_url_header_and_skip_signing_overrides() {
        let ep: EndpointSpec = serde_json::from_str(
            r#"{
                "path": "https://override.example.com/v2/play?id=1",
                "method": "GET",
                "headers": {
                    "User-Agent": "CustomUA/1.0",
                    "X-Extra": "yes"
                },
                "skip_signing": true
            }"#,
        )
        .unwrap();
        assert!(ep.skip_signing());
        assert_eq!(
            ep.headers().and_then(|h| h.get("User-Agent")).map(String::as_str),
            Some("CustomUA/1.0")
        );

        let mut base_headers = HashMap::new();
        base_headers.insert("User-Agent".to_string(), "BaseUA/1.0".to_string());
        base_headers.insert("Accept".to_string(), "application/json".to_string());

        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "override-test".to_string(),
            name: "Override Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: Vec::new(),
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: base_headers,
            field_mappings: FieldMappings::default(),
            signing: Some(SigningConfig {
                algorithm: "hmac-md5".to_string(),
                encoding: "hex".to_string(),
                header_name: "x-tr-signature".to_string(),
                timestamp_header: None,
                secret_key: "secret".to_string(),
                secret_key_encoding: None,
                mode: None,
                header_format: None,
                body_hash_max_bytes: None,
                format: "{path}".to_string(),
            }),
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        });

        let targets = provider.resolve_target_urls(ep.path()).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].0, "https://override.example.com");
        assert_eq!(targets[0].1, "https://override.example.com/v2/play?id=1");

        let headers = provider.build_request_headers(
            &ep,
            "GET",
            None,
            None,
            Some(("Authorization", "Bearer should-be-preserved")),
            "1734740000",
            "1734740000123",
        );
        assert_eq!(headers.get("user-agent").unwrap().to_str().unwrap(), "CustomUA/1.0");
        assert_eq!(headers.get("accept").unwrap().to_str().unwrap(), "application/json");
        assert_eq!(headers.get("x-extra").unwrap().to_str().unwrap(), "yes");
        assert_eq!(
            headers.get("authorization").unwrap().to_str().unwrap(),
            "Bearer should-be-preserved"
        );
        assert!(headers.get("x-tr-signature").is_none());
    }

    #[test]
    fn extracts_sign_cookie_into_stream_headers() {
        let mut base_headers = HashMap::new();
        base_headers.insert("Referer".to_string(), "https://ref.example.com".to_string());
        base_headers.insert("User-Agent".to_string(), "WinStreamTest/1.0".to_string());

        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "cookie-test".to_string(),
            name: "Cookie Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: base_headers,
            field_mappings: FieldMappings {
                streams: "data.streams".to_string(),
                stream_url: "url".to_string(),
                ..FieldMappings::default()
            },
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        });

        let doc = serde_json::json!({
            "data": {
                "streams": [
                    {
                        "url": "https://cdn.example.com/movie.m3u8",
                        "quality": "1080p",
                        "signCookie": "CloudFront-Policy=abc; CloudFront-Signature=xyz"
                    }
                ]
            }
        });
        let sources = provider.parse_streams_response(&doc, None).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(
            sources[0].headers.get("Cookie").map(String::as_str),
            Some("CloudFront-Policy=abc; CloudFront-Signature=xyz")
        );
        assert_eq!(
            sources[0].headers.get("Referer").map(String::as_str),
            Some("https://ref.example.com")
        );
        assert_eq!(
            sources[0].headers.get("User-Agent").map(String::as_str),
            Some("WinStreamTest/1.0")
        );
    }

    #[test]
    fn filters_placeholder_streams_and_reports_notice_error() {
        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "placeholder-test".to_string(),
            name: "Placeholder Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: HashMap::new(),
            field_mappings: FieldMappings {
                streams: "data.streams".to_string(),
                stream_url: "url".to_string(),
                ..FieldMappings::default()
            },
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        });

        let mixed = serde_json::json!({
            "data": {
                "streams": [
                    { "url": "https://cdn.example.com/80da52722ee7de7a4303290af6783424.mp4", "quality": "720p" },
                    { "url": "https://cdn.example.com/other/update.mp4", "quality": "480p" },
                    { "url": "https://cdn.example.com/real/movie.mp4", "quality": "1080p" }
                ]
            }
        });
        let filtered = provider.parse_streams_response(&mixed, None).unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].url, "https://cdn.example.com/real/movie.mp4");

        let only_placeholders = serde_json::json!({
            "code": 0,
            "data": {
                "streams": [
                    { "url": "https://cdn.example.com/80da52722ee7de7a4303290af6783424.mp4" },
                    { "url": "https://cdn.example.com/other/notice.mp4" }
                ]
            }
        });
        let err = provider.parse_streams_response(&only_placeholders, None).unwrap_err();
        assert!(err.contains("All returned streams were placeholder/update notices"));
        assert!(err.contains("80da52722ee7de7a4303290af6783424.mp4"));
    }

    #[test]
    fn generates_and_shares_build_tag_across_headers() {
        let tag = generate_build_tag("pfx_", "_sfx", "1734740000123", 42);
        let expected_stamp = "173474000012300042";
        let expected_hash =
            hex::encode(Md5::digest(format!("pfx_{expected_stamp}_sfx").as_bytes()));
        assert_eq!(tag, format!("{expected_stamp}.{expected_hash}"));

        let mut headers_cfg = HashMap::new();
        headers_cfg.insert("X-Client-Build".to_string(), "{build_tag}".to_string());
        headers_cfg.insert(
            "X-Client-Info".to_string(),
            r#"{"device_id":"{build_tag}"}"#.to_string(),
        );

        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "build-tag-test".to_string(),
            name: "Build Tag Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: headers_cfg,
            field_mappings: FieldMappings::default(),
            signing: None,
            auth: None,
            build_tag_prefix: Some("test-prefix-".to_string()),
            build_tag_suffix: Some("-test-suffix".to_string()),
        });

        let ep = EndpointSpec::Path("/api/test".to_string());
        let headers = provider.build_request_headers(
            &ep,
            "GET",
            None,
            None,
            None,
            "1734740000",
            "1734740000123",
        );

        let build_hdr = headers.get("x-client-build").unwrap().to_str().unwrap();
        let info_hdr = headers.get("x-client-info").unwrap().to_str().unwrap();
        assert!(!build_hdr.contains("{build_tag}"));
        assert_eq!(info_hdr, format!(r#"{{"device_id":"{build_hdr}"}}"#));
        let (stamp, hash) = build_hdr.split_once('.').unwrap();
        assert!(stamp.starts_with("1734740000123000"));
        assert_eq!(hash.len(), 32);
    }

    #[test]
    fn deserializes_optional_seasons_endpoint_and_expands_episodes() {
        let omitted: crate::providers::config::ProviderEndpoints = serde_json::from_str(
            r#"{
                "search": "/api/search?q={query}",
                "details": "/api/detail?id={id}",
                "streams": "/api/play?id={id}"
            }"#,
        )
        .unwrap();
        assert!(omitted.seasons.is_none());

        let with_seasons: crate::providers::config::ProviderEndpoints = serde_json::from_str(
            r#"{
                "search": "/api/search?q={query}",
                "details": "/api/detail?id={id}",
                "seasons": "/api/seasons?subjectId={id}",
                "streams": "/api/play?id={id}&se={season}&ep={episode}"
            }"#,
        )
        .unwrap();
        assert_eq!(
            with_seasons.seasons.as_ref().map(EndpointSpec::path),
            Some("/api/seasons?subjectId={id}")
        );

        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "seasons-ep-test".to_string(),
            name: "Seasons Endpoint Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: with_seasons,
            headers: HashMap::new(),
            field_mappings: FieldMappings {
                seasons_path: Some("data.resource.seasons".to_string()),
                ..FieldMappings::default()
            },
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        });

        let standalone_seasons = serde_json::json!({
            "data": {
                "resource": {
                    "seasons": [
                        { "se": 1, "maxEp": 2 },
                        { "se": 2, "maxEp": 1 }
                    ]
                }
            }
        });
        let eps = provider.extract_episodes_from_json(&standalone_seasons, &standalone_seasons);
        assert_eq!(eps.len(), 3);
        assert_eq!(eps[0].id, "1:1");
        assert_eq!(eps[1].id, "1:2");
        assert_eq!(eps[2].id, "2:1");
    }

    #[test]
    fn extracts_per_stream_headers_and_filters_format_and_size() {
        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "filter-headers-test".to_string(),
            name: "Filter Headers Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: HashMap::new(),
            field_mappings: FieldMappings {
                streams: "streams".to_string(),
                stream_url: "url".to_string(),
                exclude_formats: Some(vec!["DASH".to_string()]),
                min_size_mb: Some(10.0),
                ..FieldMappings::default()
            },
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        });

        let doc = serde_json::json!({
            "streams": [
                {
                    "url": "https://cdn.example.com/manifest.mpd",
                    "format": "DASH",
                    "size_mb": 900.0
                },
                {
                    "url": "https://cdn.example.com/dummy.mp4",
                    "format": "MP4",
                    "size_mb": 0.8
                },
                {
                    "url": "https://cdn.example.com/movie-1080p.mp4",
                    "format": "MP4",
                    "quality": "1080p",
                    "size_mb": 1450.5,
                    "headers": {
                        "User-Agent": "StreamUA/2.0",
                        "Referer": "https://player.example.com/",
                        "Origin": "https://player.example.com"
                    }
                }
            ]
        });

        let sources = provider.parse_streams_response(&doc, None).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].url, "https://cdn.example.com/movie-1080p.mp4");
        assert_eq!(sources[0].referer.as_deref(), Some("https://player.example.com/"));
        assert_eq!(sources[0].user_agent.as_deref(), Some("StreamUA/2.0"));
        assert_eq!(
            sources[0].headers.get("User-Agent").map(String::as_str),
            Some("StreamUA/2.0")
        );
        assert_eq!(
            sources[0].headers.get("Referer").map(String::as_str),
            Some("https://player.example.com/")
        );
        assert_eq!(
            sources[0].headers.get("Origin").map(String::as_str),
            Some("https://player.example.com")
        );

        let all_filtered = serde_json::json!({
            "streams": [
                { "url": "https://cdn.example.com/a.mpd", "format": "DASH", "size_mb": 500.0 },
                { "url": "https://cdn.example.com/b.mp4", "format": "MP4", "size_mb": 0.8 }
            ]
        });
        let err = provider.parse_streams_response(&all_filtered, None).unwrap_err();
        assert!(err.contains("2 filtered by format/size rules"));
    }

    #[test]
    fn parses_external_captions_and_merges_without_duplicates() {
        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "caps-test".to_string(),
            name: "Captions Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints::default(),
            headers: HashMap::new(),
            field_mappings: FieldMappings::default(),
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        });

        let cap_json = serde_json::json!({
            "captions": [
                { "url": "https://cdn.example.com/en.srt", "lanName": "English" },
                { "url": "https://cdn.example.com/en.srt", "lanName": "English Duplicate" },
                { "url": "https://cdn.example.com/es.vtt", "language": "Spanish" },
                { "url": "ftp://invalid.example.com/bad.srt", "lang": "Bad" }
            ]
        });

        let tracks = provider.parse_captions_response(&cap_json);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].url, "https://cdn.example.com/en.srt");
        assert_eq!(tracks[0].lang, "English");
        assert_eq!(tracks[1].url, "https://cdn.example.com/es.vtt");
        assert_eq!(tracks[1].lang, "Spanish");
    }

    #[test]
    fn parses_flat_and_sectioned_home_feeds() {
        let provider = ConfigurableJsonProvider::new(ProviderConfig {
            id: "feed-test".to_string(),
            name: "Feed Test".to_string(),
            enabled: true,
            kind: "json_rest".to_string(),
            hosts: vec!["https://api.example.com".to_string()],
            endpoints: crate::providers::config::ProviderEndpoints {
                home: Some(EndpointSpec::Path("/home".to_string())),
                movies: Some(EndpointSpec::Path("/movies".to_string())),
                series: Some(EndpointSpec::Path("/tv-series".to_string())),
                ..crate::providers::config::ProviderEndpoints::default()
            },
            headers: HashMap::new(),
            field_mappings: FieldMappings {
                id: "subject_id".to_string(),
                title: "title".to_string(),
                poster: "cover".to_string(),
                media_type: "subject_type".to_string(),
                year: "release_date".to_string(),
                ..FieldMappings::default()
            },
            signing: None,
            auth: None,
            build_tag_prefix: None,
            build_tag_suffix: None,
        });
        assert_eq!(provider.supported_feeds(), (true, true, true));

        let flat = serde_json::json!({
            "results": [
                { "subject_id": "1", "title": "Movie One", "cover": "https://img/1.jpg", "subject_type": 1, "release_date": "2026-01-01" }
            ]
        });
        let flat_items = provider.parse_feed_response(200, &flat).unwrap();
        assert_eq!(flat_items.len(), 1);
        assert_eq!(flat_items[0].id, "1");
        assert_eq!(flat_items[0].media_type, "movie");
        assert_eq!(flat_items[0].year, Some(2026));

        let sectioned = serde_json::json!({
            "sections": [
                {
                    "title": "Trending",
                    "items": [
                        { "subject_id": "10", "title": "Show A", "subject_type": 2 },
                        { "subject_id": "10", "title": "Show A Duplicate", "subject_type": 2 }
                    ]
                },
                {
                    "title": "Top Anime",
                    "subjects": [
                        { "subject_id": "20", "title": "Anime B", "subject_type": 2, "genre": "Anime,Action", "corner": "Hindi" }
                    ]
                }
            ]
        });
        let sec_items = provider.parse_feed_response(200, &sectioned).unwrap();
        assert_eq!(sec_items.len(), 2);
        assert_eq!(sec_items[0].id, "10");
        assert_eq!(sec_items[0].media_type, "series");
        assert_eq!(sec_items[0].section.as_deref(), Some("Trending"));
        assert_eq!(sec_items[1].id, "20");
        assert_eq!(sec_items[1].section.as_deref(), Some("Top Anime"));
        assert_eq!(sec_items[1].genres, vec!["Anime".to_string(), "Action".to_string()]);
        assert_eq!(sec_items[1].language.as_deref(), Some("Hindi"));

        let operating_list = serde_json::json!({
            "code": 0,
            "data": {
                "operatingList": [
                    {
                        "banner": {
                            "items": [
                                { "id": "0", "detailPath": "ifPOvfAvfq9" }
                            ]
                        }
                    },
                    {
                        "subjects": [
                            {
                                "subjectId": "99",
                                "title": "Home Movie",
                                "cover": { "url": "https://img/99.jpg" },
                                "subjectType": 1,
                                "releaseDate": "2026-02-01"
                            }
                        ]
                    }
                ]
            }
        });
        let op_items = provider.parse_feed_response(200, &operating_list).unwrap();
        assert_eq!(op_items.len(), 1);
        assert_eq!(op_items[0].id, "99");
        assert_eq!(op_items[0].title, "Home Movie");
        assert_eq!(op_items[0].poster, "https://img/99.jpg");
        assert_eq!(op_items[0].media_type, "movie");
        assert_eq!(op_items[0].year, Some(2026));
    }

    #[test]
    fn extracts_provider_dub_variants_cleanly() {
        let details_json = serde_json::json!({
            "subject_id": "4585605580068379856",
            "title": "One Piece [Hindi]",
            "dubs": [
                { "subject_id": "1216407338207298384", "lang_name": "Original Audio", "language": null },
                { "subject_id": "4585605580068379856", "lang_name": "Hindi dub", "language": null },
                { "subject_id": "4585605580068379856", "lang_name": "Duplicate Hindi", "language": null },
                { "subject_id": "6822158345752249232", "lang_name": "Tamil dub", "language": null }
            ]
        });
        let dubs = extract_dubs(&details_json, &details_json);
        assert_eq!(dubs.len(), 3);
        assert_eq!(dubs[0].id, "1216407338207298384");
        assert_eq!(dubs[0].label, "Original Audio");
        assert_eq!(dubs[1].id, "4585605580068379856");
        assert_eq!(dubs[1].label, "Hindi dub");
        assert_eq!(dubs[2].id, "6822158345752249232");
        assert_eq!(dubs[2].label, "Tamil dub");
    }
