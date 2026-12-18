use twilight_model::guild::Role;
use web::engagement::roles::{ceiling, safe_role};
use zayden_core::{ELEVATED_PERMISSIONS, StaffLevel, is_safe_role};

const GUILD: u64 = 7;

fn role(
    id: u64,
    managed: bool,
    permissions: u64,
) -> Result<Role, serde_json::Error> {
    serde_json::from_str(&format!(
        r#"{{"color":0,"colors":{{"primary_color":0}},"hoist":false,"id":"{id}","managed":{managed},"mentionable":false,"name":"r","permissions":"{permissions}","position":1,"flags":0}}"#
    ))
}

#[test]
fn safe_role_agrees_with_the_bots_check() {
    let none = ELEVATED_PERMISSIONS.difference(ELEVATED_PERMISSIONS);
    let samples = [
        (none, none.bits()),
        (none, 1 << 11),
        (ELEVATED_PERMISSIONS, ELEVATED_PERMISSIONS.bits()),
        (
            StaffLevel::Moderator.permission(),
            StaffLevel::Moderator.permission().bits(),
        ),
        (StaffLevel::Manager.permission(), StaffLevel::Manager.permission().bits()),
        (StaffLevel::Admin.permission(), StaffLevel::Admin.permission().bits()),
    ];

    for (permissions, bits) in samples {
        for managed in [false, true] {
            for id in [GUILD, 30] {
                assert_eq!(
                    safe_role(
                        GUILD.cast_signed(),
                        &role(id, managed, bits).unwrap()
                    ),
                    is_safe_role(GUILD, id, managed, permissions),
                    "id {id} managed {managed} bits {bits}"
                );
            }
        }
    }

    assert!(safe_role(GUILD.cast_signed(), &role(30, false, 1 << 11).unwrap()));
    assert!(!safe_role(GUILD.cast_signed(), &role(GUILD, false, 0).unwrap()));
    assert!(!safe_role(GUILD.cast_signed(), &role(30, true, 0).unwrap()));
    assert!(!safe_role(GUILD.cast_signed(), &role(30, false, 1 << 28).unwrap()));
}

#[test]
fn a_role_must_sit_strictly_below_the_highest_held_role() {
    let positions = [(1, 5), (2, 9), (3, 2)];

    assert_eq!(ceiling(&[1, 3], &positions), 5);
    assert!(counting::roles::below(2, ceiling(&[1], &positions)));
    assert!(!counting::roles::below(5, ceiling(&[1], &positions)));
    assert!(!counting::roles::below(1, ceiling(&[], &positions)));
}
