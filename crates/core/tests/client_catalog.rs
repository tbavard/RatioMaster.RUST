use rand::SeedableRng;
use rand::rngs::StdRng;
use ratiomaster_core::clients::catalog::EMBEDDED_JSON;
use ratiomaster_core::clients::identity::expand;
use ratiomaster_core::clients::{ClientCatalog, ClientIdentity, DEFAULT_CLIENT_NAME};
use regex::Regex;

fn catalog() -> ClientCatalog {
    ClientCatalog::load_default()
}

fn expand_seeded(template: &str, seed: u64) -> Result<String, ratiomaster_core::clients::identity::TemplateError> {
    expand(template, &mut StdRng::seed_from_u64(seed), "")
}

#[test]
fn default_catalog_contains_the_default_client() {
    let catalog = catalog();
    let profile = catalog.get(DEFAULT_CLIENT_NAME).unwrap();
    assert_eq!(profile.family.as_deref(), Some("qBittorrent"));
}

#[test]
fn lookup_is_case_insensitive_and_falls_back_to_default() {
    let catalog = catalog();
    assert_eq!(catalog.get_or_default("UTORRENT 3.3.2").name, "uTorrent 3.3.2");
    assert_eq!(catalog.get_or_default("does not exist").name, DEFAULT_CLIENT_NAME);
}

#[test]
fn families_group_versions() {
    let catalog = catalog();
    let comet = catalog.find_family("bitcomet").unwrap();
    let versions: Vec<_> = catalog.versions(comet).collect();
    assert!(versions.len() > 1);
    assert!(versions.iter().all(|v| v.family.as_deref() == Some("BitComet")));
}

#[test]
fn names_are_unique() {
    let catalog = catalog();
    let mut names: Vec<_> = catalog.profiles().iter().map(|p| p.name.to_lowercase()).collect();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
}

#[test]
fn the_catalog_has_twenty_five_profiles_in_eight_families() {
    let catalog = catalog();
    assert_eq!(catalog.profiles().len(), 25);
    let families: Vec<_> = catalog.families().iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        families,
        [
            "uTorrent",
            "BitTorrent",
            "qBittorrent",
            "Transmission",
            "Deluge",
            "rTorrent",
            "BitComet",
            "Vuze"
        ]
    );
}

#[test]
fn every_profile_has_a_usable_query_and_identity() {
    let catalog = catalog();
    for profile in catalog.profiles() {
        let identity = ClientIdentity::generate(profile, &mut StdRng::seed_from_u64(1)).unwrap();
        for placeholder in [
            "{infohash}",
            "{peerid}",
            "{port}",
            "{uploaded}",
            "{downloaded}",
            "{left}",
            "{key}",
            "{event}",
        ] {
            assert!(
                profile.query.contains(placeholder),
                "{} lacks {placeholder}",
                profile.name
            );
        }
        assert!(!profile.query.contains("event={event}"), "{}", profile.name);
        assert!(!identity.peer_id.is_empty());
        assert!(!profile.headers.is_empty());
        assert!(["HTTP/1.0", "HTTP/1.1"].contains(&profile.http_protocol.as_str()));
    }
}

#[test]
fn load_reads_custom_json() {
    let json = r#"[{"Name":"X 1.0","Query":"a={infohash}","PeerIDTemplate":"-X1000-$hex:4:false:true"}]"#;
    let catalog = ClientCatalog::load(json).unwrap();
    assert_eq!(catalog.profiles().len(), 1);
    assert_eq!(catalog.profiles()[0].name, "X 1.0");
    assert_eq!(catalog.profiles()[0].peer_id_template, "-X1000-$hex:4:false:true");
    assert_eq!(catalog.families()[0].name, "X 1.0");
}

#[test]
fn load_accepts_comments_trailing_commas_and_any_case() {
    let json = "// user file\n[{\"name\":\"X 1.0\", \"QUERY\":\"a\", \"defNumWant\": 5,},]";
    let catalog = ClientCatalog::load(json).unwrap();
    assert_eq!(catalog.profiles()[0].query, "a");
    assert_eq!(catalog.profiles()[0].def_num_want, 5);
}

#[test]
fn load_rejects_wrong_types_and_missing_names() {
    assert!(ClientCatalog::load(r#"[{"Name":"X","DefNumWant":"5"}]"#).is_err());
    assert!(ClientCatalog::load(r#"[{"Query":"missing name"}]"#).is_err());
    assert!(ClientCatalog::load("{ not json").is_err());
}

#[test]
fn the_embedded_json_text_loads_back_to_the_same_catalog() {
    let reloaded = ClientCatalog::load(EMBEDDED_JSON).unwrap();
    let names = |c: &ClientCatalog| c.profiles().iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&catalog()), names(&reloaded));
}

#[test]
fn an_empty_catalog_is_rejected() {
    assert_eq!(
        ClientCatalog::load("[]").unwrap_err().0,
        "The catalog needs at least one client."
    );
}

#[test]
fn empty_template_gives_empty_string() {
    assert_eq!(expand_seeded("", 7).unwrap(), "");
}

#[test]
fn template_without_directive_is_returned_as_is() {
    assert_eq!(expand_seeded("-AB1234-", 7).unwrap(), "-AB1234-");
}

#[test]
fn keeps_the_literal_prefix_and_generates_the_requested_length() {
    let id = expand_seeded("-UT3320-$alphanumeric:12:false:false", 7).unwrap();
    assert!(id.starts_with("-UT3320-"));
    assert_eq!(id.len(), 20);
    assert!(id[8..].chars().all(|c| c.is_ascii_alphanumeric()));
}

#[test]
fn numeric_only_uses_digits() {
    assert!(
        expand_seeded("$numeric:20:false:false", 7)
            .unwrap()
            .chars()
            .all(|c| c.is_ascii_digit())
    );
}

#[test]
fn hex_respects_case() {
    let upper = expand_seeded("$hex:64:false:true", 7).unwrap();
    assert_eq!(upper, upper.to_uppercase());
    assert!(upper.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn alphanumeric_can_be_upper_cased() {
    let value = expand_seeded("$alphanumeric:40:false:true", 7).unwrap();
    assert_eq!(value, value.to_uppercase());
}

#[test]
fn random_bytes_are_percent_encoded() {
    let id = expand_seeded("-BC0120-$random:12:true:true", 7).unwrap();
    assert!(Regex::new("^([A-Za-z0-9]|%[0-9A-F]{2})+$").unwrap().is_match(&id[8..]));
}

#[test]
fn same_seed_gives_the_same_identity() {
    let template = "$alphanumeric:16:false:false";
    assert_eq!(expand_seeded(template, 3).unwrap(), expand_seeded(template, 3).unwrap());
    assert_ne!(expand_seeded(template, 3).unwrap(), expand_seeded(template, 4).unwrap());
}

#[test]
fn malformed_directives_are_rejected() {
    for template in [
        "$alphanumeric:12",
        "$alphanumeric:x:false:false",
        "$alphanumeric:12:maybe:false",
    ] {
        let error = expand_seeded(template, 7).unwrap_err();
        assert_eq!(error.to_string(), format!("Invalid identity template '{template}'."));
    }
}

#[test]
fn hexrange_pads_lower_case_hex() {
    let value = expand_seeded("$hexrange:8:false:false", 7).unwrap();
    assert_eq!(value.len(), 8);
    assert!(value.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
    let unpadded = expand_seeded("$hexrange:0:false:false", 7).unwrap();
    assert!((1..=8).contains(&unpadded.len()));
}

#[test]
fn uint16_is_a_decimal_below_65536() {
    let value: u32 = expand_seeded("$uint16:0:false:false", 7).unwrap().parse().unwrap();
    assert!(value < 65536);
}
