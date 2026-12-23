use super::*;

/// A mod folder and a world folder of their own, removed when dropped.
struct Folders {
    root: PathBuf,
}
impl Folders {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("oxide-spc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("world")).expect("world folder");
        Self { root }
    }
    fn mods(&self) -> PathBuf {
        self.root.join("mods/sppcommands")
    }
    fn world(&self) -> PathBuf {
        self.root.join("world")
    }
    fn open(&self) -> Spc {
        let mut spc = Spc::new(self.mods());
        spc.open_world(&self.world());
        spc.lines.clear();
        spc
    }
}
impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Runs one of SPC's own commands the way the session splits it.
fn run(spc: &mut Spc, line: &str) -> Vec<String> {
    let split = java_split(line);
    let command = spc.command(split[0]).expect("a command");
    assert!(spc.run_own(command, &split, line), "{line} is SPC's own");
    std::mem::take(&mut spc.lines)
}

fn stack(id: u16, count: u8, damage: u16) -> ItemStack {
    ItemStack { id, count, damage, enchants: Default::default() }
}

#[test]
fn properties_round_trip_like_java() {
    let text = "#comment\n! another\n  key1 = value one\nkey2:two\nkey3 three\nsplit = a\\\n    b\n\
                spaced\\ key=\\u00e9\\t\nempty=\n";
    let p = Properties::parse(text);
    assert_eq!(p.get("key1"), Some("value one"));
    assert_eq!(p.get("key2"), Some("two"));
    assert_eq!(p.get("key3"), Some("three"));
    assert_eq!(p.get("split"), Some("ab"));
    assert_eq!(p.get("spaced key"), Some("é\t"));
    assert_eq!(p.get("empty"), Some(""));
    let stored = p.store("Header");
    assert!(stored.starts_with("#Header\n"));
    assert!(stored.contains("spaced\\ key=\\u00E9\\t\n"));
    assert_eq!(Properties::parse(&stored), p);
    // Settings.isEmpty: blank values take the default.
    let s = Properties::parse("gravity=\nspeed= 2.5\nfly=TRUE\ntimespeed=x\n");
    assert_eq!(s.double("gravity", 1.), 1.);
    assert_eq!(s.double("speed", 1.), 2.5);
    assert!(s.boolean("fly", false));
    assert_eq!(s.int("timespeed", 0), 0);
}

#[test]
fn numbers_print_like_java() {
    assert_eq!(java_double(1.), "1.0");
    assert_eq!(java_double(-0.5), "-0.5");
    assert_eq!(java_double(123.456), "123.456");
    assert_eq!(java_double(1e7), "1.0E7");
    assert_eq!(java_double(0.0001), "1.0E-4");
    assert_eq!(java_float(0.5), "0.5");
    assert_eq!(java_float(1e-4), "1.0E-4");
    // DecimalFormat("#.##").
    assert_eq!(two_places(12.345_678), "12.35");
    assert_eq!(two_places(10.), "10");
    assert_eq!(two_places(0.5), ".5");
    assert_eq!(two_places(-0.25), "-.25");
    assert_eq!(two_places(0.), "0");
    assert_eq!(two_places(-3.1), "-3.1");
}

#[test]
fn words_split_and_join_like_spc() {
    assert_eq!(java_split("  give  1 "), vec!["give", "", "1"]);
    assert_eq!(java_split(""), vec![""]);
    assert_eq!(rest("s my home"), "my home");
    assert_eq!(rest("set my home"), "my home");
    assert_eq!(rest("l"), "");
    assert_eq!(join(&["a", "b", ""]), "a b");
    assert_eq!(clock(25_500), [30, 1, 1]);
    assert_eq!(time_line(6000), "Day: 0 at 06:00");
}

#[test]
fn settings_round_trip() {
    let mut settings = Settings {
        gravity: 3.,
        speed: 2.5,
        fall_damage: false,
        fire_immune: true,
        flying: true,
        step_height: 1.,
        time_speed: 4,
        text_normal: 'a',
        startup: "time day".into(),
        last_rift: 7,
        schedule: Some([6, 0, 18, 30]),
        ..Settings::default()
    };
    settings.previous = DVec3::new(1.5, 65.62, -3.);
    let mut file = Properties::parse("reachdistance=8.0\n");
    settings.write(&mut file);
    assert_eq!(file.get("firedamage"), Some("true"));
    assert_eq!(file.get("stepheight"), Some("1.0"));
    assert_eq!(file.get("timeschedule3"), Some("30"));
    assert_eq!(
        file.get("reachdistance"),
        Some("8.0"),
        "other keys are kept"
    );
    let back = Settings::read(&Properties::parse(&file.store("x")));
    assert_eq!(
        back,
        Settings {
            prev_fall_damage: true,
            ..settings
        }
    );
    // A schedule only comes back once it has moved the clock (lastrift above -1).
    let mut unset = Settings {
        schedule: Some([6, 0, 18, 30]),
        ..Settings::default()
    };
    unset.last_rift = -1;
    let mut file = Properties::default();
    unset.write(&mut file);
    assert_eq!(Settings::read(&file).schedule, None);
    // Oxide keeps the clock at its own speed by default (SPC 2.11 started at 1).
    assert_eq!(Settings::read(&Properties::default()).time_speed, 0);
}

#[test]
fn opening_world_writes_mod_files_once() {
    let folders = Folders::new("open");
    std::fs::create_dir_all(folders.mods()).expect("mods");
    std::fs::write(folders.world().join("spc.settings"), "startup=msg hello\n").expect("file");
    let mut spc = Spc::new(folders.mods());
    assert_eq!(
        spc.open_world(&folders.world()).as_deref(),
        Some("msg hello")
    );
    assert_eq!(spc.lines, vec![STARTUP_LINE.to_owned()]);
    assert!(spc.in_world());
    assert!(folders.mods().join("macros").is_dir());
    let renames = Properties::load(&folders.mods().join("sppcommands.properties"));
    assert_eq!(renames.get("give"), Some("give"));
    let names = Properties::load(&folders.mods().join("itemnames.properties"));
    assert_eq!(names.get("1"), Some("stone"));
    spc.close_world();
    assert!(!spc.in_world());
    spc.lines.clear();
    assert_eq!(spc.open_world(&folders.world()), None, "once a run");
    assert!(spc.lines.is_empty());
}

#[test]
fn item_stacks_parse_by_number_and_name() {
    let folders = Folders::new("items");
    let spc = folders.open();
    let parse = |line: &str| spc.item_stack(&java_split(line));
    assert_eq!(parse("1"), Some(stack(1, 64, 0)));
    assert_eq!(parse("1 10"), Some(stack(1, 10, 0)));
    assert_eq!(parse("1 10 3"), Some(stack(1, 10, 3)));
    assert_eq!(parse("35:14 5"), Some(stack(35, 5, 14)));
    assert_eq!(parse("35^2"), Some(stack(35, 64, 2)));
    assert_eq!(parse("wool:14"), Some(stack(35, 64, 14)));
    assert_eq!(parse("diamond pickaxe"), Some(stack(278, 1, 0)));
    assert_eq!(parse("diamond pickaxe 3"), Some(stack(278, 3, 0)));
    assert_eq!(parse("diamond 5"), Some(stack(264, 5, 0)));
    assert_eq!(parse("stone 200"), Some(stack(1, MAX_COUNT, 0)));
    assert_eq!(parse("stone -4"), Some(stack(1, 0, 0)));
    assert_eq!(parse("Diamond Sword 1 40"), Some(stack(276, 1, 40)));
    assert_eq!(parse("nothing at all"), None);
    assert_eq!(parse("4000"), None);
    assert_eq!(spc.item_stack(&[]), None);
    // Subtyped blocks answer to their base names, and names to their numbers.
    assert_eq!(spc.item_id("sapling"), Some(6));
    assert_eq!(spc.item_name(263), Some("coal"));
    // A name the placed block shares gives the item, not the block.
    assert_eq!(parse("sign"), Some(stack(323, 1, 0)));
    assert_eq!(spc.item_id("bed"), Some(355));
    assert_eq!(spc.item_id("wooden door"), Some(324));
    assert_eq!(spc.item_id("cake"), Some(354));
    assert_eq!(spc.item_id("clay"), Some(82));
    assert!(spc.search("pickaxe").contains(" diamond pickaxe(278)"));
}

#[test]
fn item_names_are_renamable() {
    let folders = Folders::new("item-names");
    std::fs::create_dir_all(folders.mods()).expect("mods");
    std::fs::write(folders.mods().join("itemnames.properties"), "264=gem\n").expect("file");
    let spc = folders.open();
    assert_eq!(spc.item_id("gem"), Some(264));
    assert_eq!(spc.item_id("diamond"), None);
}

#[test]
fn aliases_expand_and_persist() {
    let folders = Folders::new("alias");
    let mut spc = folders.open();
    assert_eq!(run(&mut spc, "alias"), vec![format!("§4{PARAM}")]);
    assert_eq!(
        run(&mut spc, "alias list"),
        vec!["§fAll aliases:", "§fNone found"]
    );
    run(&mut spc, "alias g give 1");
    assert_eq!(spc.expand("g 5"), "give 1 5");
    assert_eq!(spc.expand("G 5"), "G 5", "aliases match their case");
    let mut again = folders.open();
    assert_eq!(again.expand("g"), "give 1");
    assert_eq!(
        run(&mut again, "ralias g"),
        vec!["§fAlias \"g\" successfully removed"]
    );
    assert_eq!(again.expand("g"), "g");
    assert_eq!(
        run(&mut again, "ralias g"),
        vec!["§4Could not find specified alias \"g\""]
    );
}

#[test]
fn renamed_commands_answer() {
    let folders = Folders::new("rename");
    std::fs::create_dir_all(folders.mods()).expect("mods");
    std::fs::write(
        folders.mods().join("sppcommands.properties"),
        "give=gimme\n",
    )
    .expect("file");
    let mut spc = folders.open();
    assert_eq!(spc.command("GIMME"), Some("give"));
    assert_eq!(spc.command("give"), None);
    run(&mut spc, "rename help aid");
    assert_eq!(spc.command("aid"), Some("help"));
    assert_eq!(spc.command("help"), None);
    // The rename lasts until the world closes, as in SPC.
    let spc = folders.open();
    assert_eq!(spc.command("help"), Some("help"));
}

#[test]
fn help_lists_commands_and_explains_one() {
    let folders = Folders::new("help");
    let mut spc = folders.open();
    let lines = run(&mut spc, "help");
    assert_eq!(lines[0], "§fCommands:");
    assert!(
        lines[1].starts_with("§falias, ascend, bind, bindid, biome, clear,"),
        "{}",
        lines[1]
    );
    assert_eq!(
        run(&mut spc, "help heal"),
        vec![
            "§fDescription:".to_owned(),
            format!("§f{}", COMMANDS.iter().find(|c| c.0 == "heal").unwrap().1),
            "§fSyntax:".to_owned(),
            format!(
                "§fheal {}",
                COMMANDS.iter().find(|c| c.0 == "heal").unwrap().2
            ),
            "§fExample:".to_owned(),
            format!(
                "§f/heal {}",
                COMMANDS.iter().find(|c| c.0 == "heal").unwrap().3
            ),
        ]
    );
    assert!(run(&mut spc, "help nothing").is_empty());
}

#[test]
fn keys_bind_and_unbind() {
    let folders = Folders::new("bind");
    let mut spc = folders.open();
    assert_eq!(run(&mut spc, "bind list"), vec!["§fNo key bindings found."]);
    run(&mut spc, "bind g /msg hi there");
    assert_eq!(spc.binding(34), Some("/msg hi there"));
    run(&mut spc, "bindid 35 heal");
    assert_eq!(spc.binding(35), Some("heal"));
    assert_eq!(
        run(&mut spc, "bind list"),
        vec!["§fKey bindings:", "§fG, H"]
    );
    assert_eq!(run(&mut spc, "bind nokey x"), vec!["§4Invalid keycode."]);
    assert_eq!(run(&mut spc, "bindid x y"), vec![format!("§4{PARSE}")]);
    // Kept in bindings.properties for every world.
    let mut again = folders.open();
    assert_eq!(again.binding(34), Some("/msg hi there"));
    assert_eq!(
        run(&mut again, "unbind G"),
        vec!["§fKey G was successfully unbound."]
    );
    assert_eq!(again.binding(34), None);
    assert_eq!(
        run(&mut again, "unbindid 34"),
        vec!["§4Could not find a binding for key 34"]
    );
    // SPC's "unbind all" never ran; Oxide's does.
    run(&mut again, "unbind all");
    assert_eq!(again.binding(35), None);
    assert_eq!(folders.open().binding(35), None);
}

#[test]
fn output_and_colours_affect_chat() {
    let folders = Folders::new("output");
    let mut spc = folders.open();
    assert_eq!(run(&mut spc, "msg hello  world"), vec!["§fhello  world"]);
    assert_eq!(
        run(&mut spc, "textcolor normal a"),
        vec!["§aNormal text set to a"]
    );
    assert_eq!(run(&mut spc, "msg hi"), vec!["§ahi"]);
    assert_eq!(run(&mut spc, "textcolor error"), vec![format!("§4{PARAM}")]);
    run(&mut spc, "textcolor setrandom 12");
    run(&mut spc, "textcolor normal r");
    let line = run(&mut spc, "msg x").remove(0);
    assert!(line == "§1x" || line == "§2x", "{line}");
    run(&mut spc, "textcolor reset");
    assert_eq!(
        run(&mut spc, "output"),
        Vec::<String>::new(),
        "off says nothing"
    );
    assert!(run(&mut spc, "msg quiet").is_empty());
    assert_eq!(run(&mut spc, "output"), vec!["§fOutput now turned on"]);
    assert_eq!(run(&mut spc, "clear").len(), 50);
    // Settings last for the world.
    run(&mut spc, "textcolor normal b");
    assert_eq!(folders.open().settings.text_normal, 'b');
}

#[test]
fn toggles_save_with_world() {
    let folders = Folders::new("toggles");
    let mut spc = folders.open();
    assert_eq!(run(&mut spc, "falldamage"), vec!["§fFall damage now off"]);
    assert_eq!(run(&mut spc, "firedamage"), vec!["§fFire damage now off"]);
    assert_eq!(
        run(&mut spc, "drops"),
        vec!["§fBlocks will not drop items."]
    );
    assert_eq!(
        run(&mut spc, "keepitems"),
        vec!["§fItems will be kept on death."]
    );
    assert_eq!(
        run(&mut spc, "instantkill"),
        vec!["§fInstant kill is turned on."]
    );
    assert_eq!(run(&mut spc, "longerlegs"), vec!["§fLonger legs on"]);
    assert_eq!(spc.settings.step_height, 1.);
    run(&mut spc, "setjump 3");
    run(&mut spc, "setspeed 2.5");
    let saved = folders.open().settings;
    assert!(!saved.fall_damage && saved.fire_immune && !saved.drops);
    assert!(saved.keep_items && saved.instant_kill);
    assert_eq!((saved.gravity, saved.speed), (3., 2.5));
    run(&mut spc, "setjump reset");
    assert_eq!(spc.settings.gravity, 1.);
    assert_eq!(run(&mut spc, "setspeed fast"), vec![format!("§4{PARSE}")]);
    // reset keeps the last command and whether commands are off.
    spc.settings.last_command = "heal".into();
    run(&mut spc, "reset");
    assert_eq!(spc.settings.last_command, "heal");
    assert!(spc.settings.fall_damage && !spc.settings.keep_items);
    assert_eq!(spc.settings.step_height, 0.5);
}

#[test]
fn fly_toggles_with_speed() {
    let folders = Folders::new("fly");
    let mut spc = folders.open();
    run(&mut spc, "fly");
    assert!(spc.settings.flying && !spc.settings.fall_damage);
    run(&mut spc, "fly");
    assert!(!spc.settings.flying && spc.settings.fall_damage);
    run(&mut spc, "fly 3");
    assert!(spc.settings.flying);
    assert_eq!(spc.settings.speed, 3.);
    run(&mut spc, "fly");
    assert_eq!(spc.settings.speed, 1.);
    run(&mut spc, "flymode standard");
    assert!(spc.settings.standard_fly);
}

#[test]
fn waypoints_list_and_remove() {
    let folders = Folders::new("waypoints");
    let mut spc = folders.open();
    assert_eq!(run(&mut spc, "l"), vec!["§fNo waypoints found."]);
    spc.waypoints.insert("my home".into(), [1., 65.62, 2.]);
    spc.waypoints.insert("mine".into(), [5., 12., 6.]);
    spc.save_waypoints();
    let mut again = folders.open();
    assert_eq!(again.waypoints.get("my home"), Some(&[1., 65.62, 2.]));
    assert_eq!(
        run(&mut again, "listwaypoints"),
        vec!["§fWaypoints (2): ", "§fmine, my home, "]
    );
    assert_eq!(
        run(&mut again, "rem my home"),
        vec!["§fWaypoint \"my home\" removed."]
    );
    run(&mut again, "rem mine");
    assert!(
        folders.open().waypoints.is_empty(),
        "the last one stays gone"
    );
    assert_eq!(
        run(&mut again, "rem mine"),
        vec!["§4Could not find specified waypoint."]
    );
}

#[test]
fn time_schedule_runs_once_a_day() {
    let folders = Folders::new("schedule");
    let mut spc = folders.open();
    assert_eq!(spc.scheduled_time(0), None);
    assert_eq!(
        run(&mut spc, "timeschedule 18:00 6:30"),
        vec!["§fTimeschedule set. From: 18:00 To: 6:30"]
    );
    assert_eq!(spc.settings.schedule, Some([6, 30, 18, 0]));
    // Not yet past the start time.
    assert_eq!(spc.scheduled_time(2 * 24000 + 17_000), None);
    // Past it: the next morning, and only once that day.
    assert_eq!(
        spc.scheduled_time(2 * 24000 + 18_100),
        Some(3 * 24000 + 6500)
    );
    assert_eq!(spc.settings.last_rift, 2);
    assert_eq!(spc.scheduled_time(2 * 24000 + 19_000), None);
    // An end later the same day stays on that day (SPC skipped one when the end minute
    // was less than the start hour).
    run(&mut spc, "timeschedule 20:00 20:15");
    assert_eq!(
        spc.scheduled_time(4 * 24000 + 20_100),
        Some(4 * 24000 + 20_250)
    );
    run(&mut spc, "timeschedule 20:30 20:10");
    assert_eq!(
        spc.scheduled_time(5 * 24000 + 20_600),
        Some(6 * 24000 + 20_166)
    );
    assert_eq!(run(&mut spc, "timeschedule 1"), vec![format!("§4{PARAM}")]);
    assert_eq!(
        run(&mut spc, "timeschedule a b"),
        vec![format!("§4{PARSE}")]
    );
    run(&mut spc, "timeschedule reset");
    assert_eq!(spc.scheduled_time(7 * 24000 + 21_000), None);
}

#[test]
fn stacks_merge_before_free_slots() {
    let mut slots = [None; 45];
    slots[9] = Some(stack(1, 120, 0));
    slots[37] = Some(stack(1, 64, 0));
    // No stack limit: onto equal stacks up to 127, hotbar first, then the first free slot.
    let mut give = stack(1, 70, 0);
    assert!(add_to_inventory(&mut slots, &mut give, false));
    assert_eq!(slots[37], Some(stack(1, 127, 0)));
    assert_eq!(slots[9], Some(stack(1, 127, 0)));
    assert_eq!(slots[36], None);
    let mut give = stack(1, 100, 0);
    assert!(add_to_inventory(&mut slots, &mut give, false));
    assert_eq!(slots[36], Some(stack(1, 100, 0)));
    // A different damage is a different item.
    let mut wool = stack(35, 3, 4);
    assert!(add_to_inventory(&mut slots, &mut wool, false));
    assert_eq!(slots[38], Some(stack(35, 3, 4)));
    // The stack limit: InventoryPlayer's own rules.
    let mut slots = [None; 45];
    let mut give = stack(1, 100, 0);
    assert!(add_to_inventory(&mut slots, &mut give, true));
    assert_eq!(slots[36], Some(stack(1, 64, 0)));
    assert_eq!(slots[37], Some(stack(1, 36, 0)));
    // A full inventory keeps the rest in the stack.
    let mut full = [Some(stack(2, 1, 0)); 45];
    let mut give = stack(1, 5, 0);
    assert!(!add_to_inventory(&mut full, &mut give, false));
    assert_eq!(give.count, 5);
}
