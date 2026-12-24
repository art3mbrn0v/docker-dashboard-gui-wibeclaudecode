use super::*;

const FILE: &str = r#"# My stack
name: demo

services:
  # The front page
  web:
    image: nginx:alpine # pinned later
    ports:
      # only for this machine
      - "127.0.0.1:80:80" # site
      - "443:443"
    environment:
      LEVEL: debug   # noisy
      PORT: 80
  db:
    image: "postgres:17"
    volumes: ["data:/var/lib/postgresql"] # keep
    command: >
      postgres
      # not a comment
      -c fsync=on

# Shared
volumes:
  data:
"#;

fn list(text: &str, service: &str, list: List) -> Vec<String> {
    let entries = entries(&parse(text).unwrap(), service, list).unwrap();
    entries.into_iter().map(|e| e.text).collect()
}

#[test]
fn one_value_changes_one_line() {
    let new = set_text(FILE, &["services", "web", "image"], "nginx:1.29").unwrap();
    assert_eq!(new, FILE.replace("nginx:alpine #", "nginx:1.29 #"));
    let new = set_text(FILE, &["name"], "other").unwrap();
    assert_eq!(new, FILE.replace("name: demo", "name: other"));
    // Setting it to the same value changes nothing but the quotes.
    let new = set_text(FILE, &["services", "db", "image"], "postgres:17").unwrap();
    assert_eq!(new, FILE.replace("\"postgres:17\"", "postgres:17"));
}

#[test]
fn new_keys_go_to_the_end_of_their_service() {
    let new = set_text(FILE, &["services", "web", "restart"], "no").unwrap();
    assert_eq!(
        new,
        FILE.replace("PORT: 80\n", "PORT: 80\n    restart: \"no\"\n")
    );
    let path = ["services", "web", "healthcheck", "test"];
    let new = set_text(FILE, &path, "curl -f http://localhost").unwrap();
    assert!(new.contains("    healthcheck:\n      test: \"curl -f http://localhost\"\n  db:"));
    assert_eq!(set_text(&new, &path, "").unwrap(), FILE);
}

#[test]
fn entries_keep_their_comments() {
    assert_eq!(
        list(FILE, "web", List::Ports),
        ["127.0.0.1:80:80", "443:443"]
    );
    let rows = [
        Row::Change(0, "8080:80".into()),
        Row::Keep(1),
        Row::New("22:22".into()),
    ];
    let new = set_entries(FILE, "web", List::Ports, &rows).unwrap();
    let expected = FILE
        .replace("\"127.0.0.1:80:80\" #", "\"8080:80\" #")
        .replace("- \"443:443\"\n", "- \"443:443\"\n      - \"22:22\"\n");
    assert_eq!(new, expected);
    let new = set_entries(FILE, "web", List::Ports, &[Row::Keep(0)]).unwrap();
    assert_eq!(new, FILE.replace("      - \"443:443\"\n", ""));
    let new = set_entries(FILE, "web", List::Ports, &[]).unwrap();
    assert!(!new.contains("ports:") && new.contains("LEVEL: debug   # noisy"));
}

#[test]
fn mappings_and_one_line_lists_are_understood() {
    assert_eq!(
        list(FILE, "web", List::Environment),
        ["LEVEL=debug", "PORT=80"]
    );
    let rows = [
        Row::Keep(0),
        Row::Change(1, "PORT=81".into()),
        Row::New("A=b c".into()),
    ];
    let new = set_entries(FILE, "web", List::Environment, &rows).unwrap();
    assert!(new.contains("LEVEL: debug   # noisy\n      PORT: \"81\"\n      A: \"b c\"\n"));
    let twice = [Row::Keep(0), Row::New("LEVEL=x".into())];
    assert!(set_entries(FILE, "web", List::Environment, &twice).is_err());

    let rows = [Row::Keep(0), Row::New("./conf:/etc/conf:ro".into())];
    let new = set_entries(FILE, "db", List::Volumes, &rows).unwrap();
    assert!(new.contains(
        "    volumes: # keep\n      - data:/var/lib/postgresql\n      - ./conf:/etc/conf:ro\n"
    ));
    assert!(new.contains("      # not a comment\n"));
}

#[test]
fn long_forms_are_kept_but_not_changed() {
    let text =
        "services:\n  web:\n    ports:\n    - target: 80\n      published: 8080\n    - 90:90\n";
    let value = parse(text).unwrap();
    let found = entries(&value, "web", List::Ports).unwrap();
    assert!(found[0].complex && found[0].text == "8080:80");
    let new = set_entries(text, "web", List::Ports, &[Row::Keep(0)]).unwrap();
    assert_eq!(new, text.replace("    - 90:90\n", ""));
    let command = "services:\n  web:\n    command: [a, b]\n";
    assert!(set_text(command, &["services", "web", "command"], "x").is_err());
}

#[test]
fn a_file_grows_from_nothing() {
    let mut mine = BTreeSet::new();
    let text = add_service(EMPTY, "web", "nginx:alpine").unwrap();
    let volume = [Row::New("data:/data".into())];
    let text = set_entries(&text, "web", List::Volumes, &volume).unwrap();
    let text = declare_used(&text, &mut mine).unwrap();
    let expected = "services:\n  web:\n    image: nginx:alpine\n    volumes:\n      - data:/data\n\nvolumes:\n  data:\n";
    assert_eq!(text, expected);
    assert!(add_service(&text, "web", "x").is_err());
    let external = set_external(&text, "volumes", "data", true).unwrap();
    assert_eq!(external, format!("{expected}    external: true\n"));
    assert!(declared(&parse(&external).unwrap())[0].external);
    assert_eq!(
        set_external(&external, "volumes", "data", false).unwrap(),
        text
    );
    // The name is still being typed: the unfinished one does not stay behind.
    let path = [Row::Change(0, "database:/data".into())];
    let text = set_entries(&text, "web", List::Volumes, &path).unwrap();
    let text = declare_used(&text, &mut mine).unwrap();
    assert_eq!(
        text,
        expected
            .replace("data:/", "database:/")
            .replace("  data:\n", "  database:\n")
    );
    assert_eq!(
        add_service("", "a", "b").unwrap(),
        "services:\n  a:\n    image: b\n"
    );
    assert_eq!(
        add_service("services: {}\n", "a", "b").unwrap(),
        "services:\n  a:\n    image: b\n"
    );
}

#[test]
fn fields_and_short_forms_match() {
    for (list, text) in [
        (List::Ports, "127.0.0.1:80:80"),
        (List::Ports, "80"),
        (List::Volumes, "/data"),
        (List::Volumes, "a:/b"),
        (List::Volumes, "./a:/b:ro"),
        (List::Environment, "A=b=c"),
        (List::Networks, "front"),
    ] {
        let cells = split(list, text).unwrap();
        assert_eq!(join(list, &cells).as_deref(), Some(text));
    }
    assert_eq!(split(List::Ports, "${P:-80}:80"), None);
    assert_eq!(
        join(List::Volumes, &["a".into(), String::new(), String::new()]),
        None
    );
}

#[test]
fn what_the_user_declared_stays() {
    let mut mine = BTreeSet::new();
    let text = set_entries(FILE, "db", List::Volumes, &[]).unwrap();
    assert!(
        declare_used(&text, &mut mine)
            .unwrap()
            .ends_with("# Shared\nvolumes:\n  data:\n")
    );
}

#[test]
fn one_image_of_a_dockerfile_is_chosen() {
    let text = "services:\n  web:\n    build: ./app\n    restart: always\n";
    let (build, target) = (["services", "web", "build"], "target");
    let target = [build[0], build[1], build[2], target];
    let new = set_field(text, &target, "web").unwrap();
    let expected = "    build:\n      context: ./app\n      target: web\n";
    assert!(new.contains(expected), "{new}");
    // The folder can still be changed where it was.
    let other = set_field(&new, &build, "./b").unwrap();
    assert_eq!(other, new.replace("./app", "./b"));
    assert!(!set_field(&new, &target, "").unwrap().contains("target"));
    assert_eq!(
        set_field(text, &build, "./b").unwrap(),
        text.replace("./app", "./b")
    );
}

#[test]
fn unsafe_places_are_refused_not_broken() {
    for text in [
        "services: {web: {image: a}}\n",
        "x: &a\n  image: b\nservices:\n  web: *a\n",
        "services:\n  web: {image: a}\n",
    ] {
        let result = set_text(text, &["services", "web", "restart"], "always");
        assert_eq!(result, Err(REFUSED.to_owned()), "{text}");
    }
    // An anchor used elsewhere must not disappear.
    let text = "services:\n  a:\n    image: &i nginx\n  b:\n    image: *i\n";
    assert!(set_text(text, &["services", "a", "image"], "x").is_err());
    assert!(parse("services:\n  a: 1\n  a: 2\n").is_err());
    assert!(parse("- a\n").is_err());
}

#[test]
fn any_text_survives_quoting() {
    for text in [
        "no", "80:80", "a: b", "a #b", "\"", "\\", "'", " x ", "yes", "1.0", "~", "*a", "é", "@x",
        "a\tb",
    ] {
        let new = set_text(FILE, &["services", "web", "command"], text).unwrap();
        let value = parse(&new).unwrap();
        assert_eq!(
            field(&value, &["services", "web", "command"]),
            Field::Text(text.into())
        );
    }
    let windows = "services:\r\n  a:\r\n    image: b\r\n";
    let new = set_text(windows, &["services", "a", "image"], "c").unwrap();
    assert_eq!(new, windows.replace("image: b", "image: c"));
}
