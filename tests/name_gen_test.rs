use zootree::core::name_gen::NameGenerator;

#[test]
fn test_generate_name_format() {
    let gen = NameGenerator::new();
    let name = gen.generate();
    let parts: Vec<&str> = name.split('-').collect();
    assert_eq!(parts.len(), 2, "name should be adjective-noun: {}", name);
    assert!(parts[0].chars().all(|c| c.is_ascii_lowercase()));
    assert!(parts[1].chars().all(|c| c.is_ascii_lowercase()));
}

#[test]
fn test_generate_unique_names() {
    let gen = NameGenerator::new();
    let names: Vec<String> = (0..20).map(|_| gen.generate()).collect();
    let unique: std::collections::HashSet<&String> = names.iter().collect();
    assert!(unique.len() > 1, "should generate different names");
}

#[test]
fn test_generate_with_existing_avoids_collision() {
    let gen = NameGenerator::new();
    let first = gen.generate();
    let existing = vec![first.clone()];
    let second = gen.generate_avoiding(&existing).unwrap();
    assert_ne!(first, second);
}

#[test]
fn every_candidate_including_suffix_is_checked_and_exhaustion_is_an_error() {
    let mut checked = Vec::new();
    let err =
        NameGenerator::select_available(["tall-wren", "tall-wren-7"].map(str::to_string), |name| {
            checked.push(name.to_string());
            Ok(false)
        })
        .unwrap_err();
    assert_eq!(checked, ["tall-wren", "tall-wren-7"]);
    assert!(err.to_string().contains("no available workspace name"));

    let name = NameGenerator::select_available(
        ["tall-wren", "tall-wren-7", "tall-wren-8"].map(str::to_string),
        |name| Ok(name.ends_with("-8")),
    )
    .unwrap();
    assert_eq!(name, "tall-wren-8");
}

#[test]
fn allocation_check_error_stops_instead_of_trying_another_name() {
    let mut checked = 0;
    let err =
        NameGenerator::select_available(["tall-wren", "calm-fox"].map(str::to_string), |_| {
            checked += 1;
            anyhow::bail!("Git query failed")
        })
        .unwrap_err();
    assert_eq!(checked, 1);
    assert_eq!(err.to_string(), "Git query failed");
}
