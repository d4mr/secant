//! The pure parts of the shell: flag parsing and system materials. The
//! tables that turn AppKit's events into Secant's input are core's
//! (`secant::macos_input`, tested in `tests/macos_input.rs`).

use secant_shell::SystemMaterial;
use secant_shell::args::{Args, Flag};

const FLAGS: &[Flag] = &[
    Flag::value("--cover", "0..1", "tint cover"),
    Flag::value("--seed", "L,S,hue", "theme seed"),
    Flag::switch("--light", "start light"),
];

#[test]
fn flags_parse_in_both_spellings() {
    let args = Args::parse("depth", FLAGS, ["--cover", "0.5", "--seed=0.2,0.8,283", "--light"]).unwrap();
    assert_eq!(args.number::<f32>("--cover").unwrap(), Some(0.5));
    assert_eq!(args.numbers::<3>("--seed").unwrap(), Some([0.2, 0.8, 283.0]));
    assert!(args.has("--light"));
    assert_eq!(args.get("--missing"), None);
    let none = Args::parse("depth", FLAGS, Vec::<String>::new()).unwrap();
    assert_eq!(none.number::<f32>("--cover").unwrap(), None);
}

#[test]
fn flag_mistakes_say_what_to_do() {
    let unknown = Args::parse("depth", FLAGS, ["--cove", "1"]).unwrap_err();
    assert!(unknown.contains("`--cove` is not a flag") && unknown.contains("Did you mean `--cover`?"), "{unknown}");
    assert!(unknown.contains("--seed L,S,hue"), "the usage comes with it: {unknown}");
    let missing = Args::parse("depth", FLAGS, ["--cover"]).unwrap_err();
    assert!(missing.contains("`--cover` needs a value (0..1)"), "{missing}");
    let valued = Args::parse("depth", FLAGS, ["--light=yes"]).unwrap_err();
    assert!(valued.contains("is a switch and takes no value"), "{valued}");
    let shape = Args::parse("depth", FLAGS, ["--seed", "0.2,0.8"]).unwrap().numbers::<3>("--seed").unwrap_err();
    assert!(shape.contains("wants 3 numbers"), "{shape}");
    let help = Args::parse("depth", FLAGS, ["--help"]).unwrap_err();
    assert!(help.contains("--light") && help.contains("start light"), "{help}");
}

#[test]
fn system_materials_round_trip_by_name_and_number() {
    for m in SystemMaterial::CYCLE {
        assert_eq!(SystemMaterial::from_name(&m.name()), Some(m));
    }
    assert_eq!(SystemMaterial::from_name("HUD"), Some(SystemMaterial::HudWindow));
    assert_eq!(SystemMaterial::from_name("under-window").map(|m| m.code()), Some(21));
    assert_eq!(SystemMaterial::from_name("26"), Some(SystemMaterial::Raw(26)));
    assert_eq!(SystemMaterial::from_name("glassy"), None);
    let mut m = SystemMaterial::HudWindow;
    for _ in 0..SystemMaterial::CYCLE.len() {
        m = m.next();
    }
    assert_eq!(m, SystemMaterial::HudWindow, "the cycle comes back around");
}
