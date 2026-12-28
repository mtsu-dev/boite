//! The palettes: those that come with Boite, and the ones a person makes out of them. Each is five colours that a person
//! chooses, and details that follow them where the palette does not say.

use super::{
    ACCENTED, HUES, Theme,
    mix::{self, READABLE, blend, contrast, mix, readable, rgb, toward},
    veil,
};
use crate::texts::Text;
use egui::Color32;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// What a person chooses a colour for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Background,
    Frame,
    Surface,
    Ink,
    Accent,
}

impl Role {
    pub const ALL: [Self; 5] = [Self::Background, Self::Frame, Self::Surface, Self::Ink, Self::Accent];

    /// The details that follow it again once a person changes it.
    const fn leads(self) -> &'static [Detail] {
        use Detail::{
            AccentSoft, Active, Border, Card, Code, CodeInk, Edge, FrameEdge, Hover, Muted, Raised, Selection, Subtle,
        };
        match self {
            Self::Background => &[Card, Border, Edge, FrameEdge, Selection],
            Self::Frame => &[FrameEdge, Hover, Active],
            Self::Surface => &[Card, Raised, Code],
            Self::Ink => &[Muted, Subtle, Border, Edge, FrameEdge, Hover, Active, Selection, CodeInk],
            Self::Accent => &[AccentSoft],
        }
    }
}

/// What a palette may say besides, in the order of its table.
#[derive(Clone, Copy)]
enum Detail {
    Card,
    Raised,
    Muted,
    Subtle,
    Border,
    Edge,
    FrameEdge,
    Hover,
    Active,
    Selection,
    AccentSoft,
    Code,
    CodeInk,
    Success,
    Danger,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Colours {
    roles: [u32; 5],
    #[serde(default)]
    details: [Option<u32>; 16],
}

pub struct Palette {
    pub name: Text,
    dark: Colours,
    /// None for one that is only dark.
    light: Option<Colours>,
}

const fn colours(roles: [u32; 5], details: [u32; 16]) -> Colours {
    let mut all = [None; 16];
    let mut at = 0;
    while at < all.len() {
        all[at] = Some(details[at]);
        at += 1;
    }
    Colours { roles, details: all }
}

/// Those that come with Boite, besides its own. Their sources are in `packages/ui/public/theme-licenses.txt`.
pub static PALETTES: [Palette; 6] = [
    Palette {
        name: Text("OLED", "OLED"),
        dark: colours(
            [0x00_00_00, 0x00_00_00, 0x15_15_18, 0xe6_e7_eb, 0x8c_bc_ff],
            [
                0x0d_0d_0d, 0x1c_1c_21, 0xbf_c2_cb, 0xb0_b2_bc, 0x23_23_29, 0x36_36_40, 0x23_23_29, 0x16_16_1d,
                0x23_23_31, 0x26_38_4f, 0x15_27_3f, 0x00_00_00, 0xe6_e7_eb, 0x8f_cc_b0, 0xf0_9a_ab, 0xe1_c1_8b,
            ],
        ),
        light: None,
    },
    Palette {
        name: Text("Catppuccin", "Catppuccin"),
        dark: colours(
            [0x1e_1e_2e, 0x15_16_1f, 0x2e_2e_3c, 0xd0_d9_f6, 0xcb_a6_f7],
            [
                0x26_25_33, 0x34_35_48, 0xc8_d0_ed, 0xbd_c6_e1, 0x31_32_44, 0x45_47_5a, 0x31_32_44, 0x31_32_44,
                0x45_47_5a, 0x45_47_5a, 0x31_30_47, 0x11_11_1b, 0xcd_d6_f4, 0xa6_e3_a1, 0xf3_8b_a8, 0xf9_e2_af,
            ],
        ),
        light: Some(colours(
            [0xef_f1_f5, 0xd9_dd_e5, 0xff_ff_ff, 0x2d_2f_46, 0x88_39_ef],
            [
                0xf6_f8_fd, 0xe1_e6_f0, 0x35_37_4b, 0x3c_3e_50, 0xcc_d0_da, 0xbc_c0_cc, 0xcc_d0_da, 0xe6_e9_ef,
                0xcc_d0_da, 0xbc_c0_cc, 0xe6_de_f5, 0xe6_e9_ef, 0x4c_4f_69, 0x40_a0_2b, 0xd2_0f_39, 0xdf_8e_1d,
            ],
        )),
    },
    Palette {
        name: Text("Tokyo Night", "Tokyo Night"),
        dark: colours(
            [0x1a_1b_26, 0x12_12_1a, 0x27_2a_3d, 0xc6_d0_fb, 0x7a_a2_f7],
            [
                0x22_22_2b, 0x2e_32_45, 0xbf_c7_ef, 0xb6_be_e6, 0x29_2e_42, 0x3b_42_61, 0x29_2e_42, 0x1f_23_35,
                0x29_2e_42, 0x34_3f_63, 0x22_32_51, 0x0c_0e_14, 0xc0_ca_f5, 0x9e_ce_6a, 0xf7_76_8e, 0xe0_af_68,
            ],
        ),
        light: Some(colours(
            [0xe1_e2_e7, 0xc9_ce_dc, 0xee_ef_f5, 0x0e_2b_59, 0x2e_7d_e9],
            [
                0xe4_e9_f7, 0xd2_d6_e9, 0x22_32_5a, 0x2d_3a_5a, 0xb4_b5_b9, 0x89_90_b3, 0xb4_b5_b9, 0xd0_d5_e3,
                0xc4_c8_da, 0xaf_b8_d9, 0xcd_d9_ee, 0xd0_d5_e3, 0x37_60_bf, 0x58_75_39, 0xc6_43_43, 0x8c_6c_3e,
            ],
        )),
    },
    Palette {
        name: Text("Nord", "Nord"),
        dark: colours(
            [0x2e_34_40, 0x25_2a_34, 0x3e_45_55, 0xf9_fb_fc, 0x88_c0_d0],
            [
                0x36_3c_48, 0x44_4d_5f, 0xee_f2_f9, 0xe2_e8_f1, 0x43_4c_5e, 0x4c_56_6a, 0x3b_42_52, 0x3b_42_52,
                0x43_4c_5e, 0x52_5b_6f, 0x35_4b_58, 0x24_29_33, 0xec_ef_f4, 0xa3_be_8c, 0xbf_61_6a, 0xeb_cb_8b,
            ],
        ),
        light: Some(colours(
            [0xec_ef_f4, 0xd5_db_e6, 0xff_ff_ff, 0x2e_34_40, 0x5e_81_ac],
            [
                0xf2_f6_fd, 0xde_e4_ef, 0x34_3b_4a, 0x3b_44_55, 0xd8_de_e9, 0xb5_bf_ce, 0xc4_cd_d9, 0xe5_e9_f0,
                0xd8_de_e9, 0xbc_d1_dc, 0xdc_e5_ef, 0xe5_e9_f0, 0x2e_34_40, 0xa3_be_8c, 0xbf_61_6a, 0xeb_cb_8b,
            ],
        )),
    },
    Palette {
        name: Text("Gruvbox", "Gruvbox"),
        dark: colours(
            [0x28_28_28, 0x1c_1f_20, 0x3a_38_37, 0xf4_e3_ba, 0xfe_80_19],
            [
                0x2f_2f_2f, 0x43_3f_3d, 0xeb_da_b5, 0xe0_d1_ae, 0x3c_38_36, 0x50_49_45, 0x3c_38_36, 0x32_30_2f,
                0x50_49_45, 0x66_5c_54, 0x47_35_22, 0x1d_20_21, 0xeb_db_b2, 0xb8_bb_26, 0xfb_49_34, 0xfa_bd_2f,
            ],
        ),
        light: Some(colours(
            [0xfb_f1_c7, 0xec_dc_b3, 0xff_fe_f8, 0x3a_37_35, 0xaf_3a_03],
            [
                0xff_f7_d4, 0xf4_e4_bb, 0x43_3e_3a, 0x4b_45_40, 0xd5_c4_a1, 0xbd_ae_93, 0xd5_c4_a1, 0xf2_e5_bc,
                0xeb_db_b2, 0xd5_c4_a1, 0xf0_d9_b5, 0xf2_e5_bc, 0x3c_38_36, 0x79_74_0e, 0x9d_00_06, 0xb5_76_14,
            ],
        )),
    },
    Palette {
        name: Text("Amethyst", "Amethyst"),
        dark: colours(
            [0x18_12_23, 0x09_07_13, 0x29_20_3a, 0xee_e5_ff, 0xbf_a1_ff],
            [
                0x1f_18_2e, 0x32_26_44, 0xd9_ca_ef, 0xca_b9_e1, 0x3b_2a_54, 0x57_40_71, 0x33_25_45, 0x2b_20_40,
                0x43_27_61, 0x58_38_7c, 0x39_25_4f, 0x11_0e_1c, 0xee_e5_ff, 0x97_d9_bd, 0xed_a9_cc, 0xe1_c1_8b,
            ],
        ),
        light: Some(colours(
            [0xf5_f2_f9, 0xe5_dc_f2, 0xff_ff_ff, 0x3d_2c_56, 0x70_48_ad],
            [
                0xfd_fa_ff, 0xee_e5_f7, 0x46_35_5a, 0x51_3f_65, 0xde_d1_ec, 0xc9_b5_dd, 0xd9_c9_e9, 0xf0_e9_f8,
                0xe6_d8_f2, 0xda_c5_ee, 0xed_e2_f8, 0xf2_ed_f8, 0x3d_2c_56, 0x34_75_5d, 0xa1_45_72, 0x86_63_25,
            ],
        )),
    },
];

impl Palette {
    pub fn colours(&self, dark: bool) -> Colours {
        self.light.filter(|_| !dark).unwrap_or(self.dark)
    }

    pub const fn is_only_dark(&self) -> bool {
        self.light.is_none()
    }
}

impl Colours {
    /// Those of Boite itself, with this accent.
    pub fn own(dark: bool, accent: usize) -> Self {
        let theme = Theme::plain(dark, accent);
        let roles = [theme.background, theme.frame, theme.surface_2, theme.foreground, theme.accent];
        Self { roles: roles.map(mix::number), details: [None; 16] }
    }

    pub fn of(&self, role: Role) -> u32 {
        self.roles[role as usize]
    }

    /// The same with another colour, which the details that depend on it follow.
    pub fn with(mut self, role: Role, colour: u32) -> Self {
        self.roles[role as usize] = colour;
        role.leads().iter().for_each(|detail| self.details[*detail as usize] = None);
        self
    }

    fn detail(&self, detail: Detail) -> Option<u32> {
        self.details[detail as usize]
    }

    fn card(&self) -> u32 {
        self.detail(Detail::Card).unwrap_or_else(|| mix(self.of(Role::Background), self.of(Role::Surface), 0.45))
    }

    fn raised(&self) -> u32 {
        self.detail(Detail::Raised).unwrap_or_else(|| mix(self.of(Role::Surface), self.of(Role::Ink), 0.055))
    }

    /// All that a text can stand on.
    fn grounds(&self) -> [u32; 5] {
        [self.of(Role::Background), self.of(Role::Frame), self.card(), self.of(Role::Surface), self.raised()]
    }

    /// How well the text can be read where it is the worst.
    pub fn contrast(&self) -> f32 {
        mix::least(self.of(Role::Ink), &self.grounds())
    }

    /// The same colours, moved until the text can be read on all of them.
    pub fn readable(self) -> Self {
        let ground = self.of(Role::Background);
        let ink = readable(self.of(Role::Ink), &[ground], 7.0);
        let mut next = self.with(Role::Ink, ink);
        let reads = |colour| contrast(ink, colour) >= 5.0;
        next.roles[Role::Frame as usize] = toward(self.of(Role::Frame), ground, reads);
        next.roles[Role::Surface as usize] =
            toward(self.of(Role::Surface), ground, |surface| reads(mix(surface, ink, 0.055)));
        for detail in [Detail::Card, Detail::Raised] {
            let moved = next.detail(detail).map(|colour| toward(colour, ground, reads));
            next.details[detail as usize] = moved;
        }
        next
    }

    /// All the colours of the window, made of these.
    pub fn theme(&self, dark: bool) -> Theme {
        let [ground, frame, surface, ink, accent] = self.roles;
        let grounds = self.grounds();
        let or = |detail, from, share| rgb(self.detail(detail).unwrap_or_else(|| mix(from, ink, share)));
        let quiet = |detail, share| {
            readable(self.detail(detail).unwrap_or_else(|| mix(ink, ground, share)), &grounds, READABLE)
        };
        let plain = Theme::plain(dark, super::ACCENT);
        let told = |detail, plain| self.detail(detail).map_or(plain, |colour| rgb(told(colour, &grounds)));
        let (muted, live) = (quiet(Detail::Muted, 0.3), told(Detail::Live, plain.live));
        let danger = told(Detail::Danger, plain.danger);
        let code = self.detail(Detail::Code).unwrap_or(surface);
        let through = |colour: Color32, alpha| veil(colour.r(), colour.g(), colour.b(), alpha);
        let tint = |dark_tint, light_tint| rgb(mix(surface, if dark { dark_tint } else { light_tint }, 0.12));
        let pull = |colour, share| blend(muted, mix::number(colour), share);
        let (works, rests) =
            if dark { (accent, mix(accent, ground, 0.17)) } else { (mix(accent, ink, 0.4), mix(accent, ink, 0.46)) };
        Theme {
            dark,
            background: rgb(ground),
            frame: rgb(frame),
            frame_edge: or(Detail::FrameEdge, ground, 0.18),
            surface_2: rgb(surface),
            surface_3: rgb(self.raised()),
            border: or(Detail::Border, ground, 0.12),
            edge: or(Detail::Edge, ground, 0.24),
            hover: or(Detail::Hover, frame, 0.06),
            active: or(Detail::Active, frame, 0.11),
            foreground: rgb(ink),
            muted: rgb(muted),
            subtle: rgb(quiet(Detail::Subtle, 0.45)),
            accent: rgb(accent),
            accent_soft: self.detail(Detail::AccentSoft).map_or(through(rgb(accent), 46), rgb),
            accent_edge: through(rgb(accent), 89),
            accent_ink: rgb(readable(ground, &[accent], READABLE)),
            accent_text: rgb(readable(accent, &grounds, READABLE)),
            live,
            live_soft: through(live, 31),
            success: told(Detail::Success, plain.success),
            danger,
            suggestion: blend(surface, ink, 0.55),
            selection: or(Detail::Selection, ground, 0.22),
            card: rgb(self.card()),
            code: rgb(code),
            code_ink: rgb(readable(self.detail(Detail::CodeInk).unwrap_or(ink), &[code], READABLE)),
            switch_rim: blend(surface, ink, 0.6),
            wave_think: blend(ground, ink, 0.48),
            wave_read: blend(ground, ink, 0.55),
            wave_edit: rgb(works),
            rest_edit: rgb(rests),
            pull_open: pull(live, 0.7),
            pull_closed: pull(danger, 0.6),
            said: if dark { rgb(mix(self.card(), accent, 0.13)) } else { rgb(mix(ground, accent, 0.2)) },
            gone: tint(0xc7_7b_78, 0xb0_5f_56),
            come: tint(0x84_b7_9a, 0x63_97_6c),
            ..*plain
        }
    }
}

/// A colour that says how something stands, moved until it can be read, on a wash of itself too.
fn told(colour: u32, grounds: &[u32]) -> u32 {
    let reads = |ink, ground| contrast(ink, ground) >= READABLE;
    let washed = |ink, ground| reads(ink, ground) && reads(ink, mix(ground, ink, 0.14));
    toward(colour, mix::end(grounds), |ink| grounds.iter().all(|ground| washed(ink, *ground)))
}

impl Theme {
    /// That of Boite itself with an accent, by its place among the hues.
    pub fn plain(dark: bool, accent: usize) -> &'static Self {
        let (on_dark, on_light) = &ACCENTED[accent.min(HUES.len() - 1)];
        if dark { on_dark } else { on_light }
    }

    /// The same with a hue that is none of them.
    pub fn hued(dark: bool, hue: u16) -> Self {
        super::tinted(dark, f32::from(hue))
    }

    /// The colours that a person chose, or those of Boite. They are nobody's but who asks: one that follows the pointer
    /// has another at each frame.
    pub fn chosen(colours: Option<Colours>, dark: bool, accent: usize) -> Self {
        /// Those of the palettes, by night and by day: a page draws them all.
        static MADE: LazyLock<Vec<[Theme; 2]>> = LazyLock::new(|| {
            let of = |palette: &Palette| [true, false].map(|dark| palette.colours(dark).theme(dark));
            PALETTES.iter().map(of).collect()
        });
        let Some(colours) = colours else { return *Self::plain(dark, accent) };
        let known = PALETTES.iter().position(|palette| palette.colours(dark) == colours);
        known.map_or_else(|| colours.theme(dark), |at| MADE[at][usize::from(!dark)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::tone::Tone;

    #[test]
    fn the_text_of_every_palette_can_be_read() {
        for (palette, dark) in PALETTES.iter().flat_map(|palette| [(palette, true), (palette, false)]) {
            let colours = palette.colours(dark);
            let theme = colours.theme(dark);
            let name = palette.name.0;
            for ink in [theme.muted, theme.subtle, theme.success, theme.danger, theme.live, theme.accent_text] {
                let least = mix::least(mix::number(ink), &colours.grounds());
                assert!(least >= READABLE, "{ink:?} of {name} has {least}");
            }
            for tone in [Tone::Well, Tone::Low, Tone::End] {
                let least = mix::least(mix::number(tone.text(&theme)), &colours.grounds());
                assert!(least >= READABLE, "{tone:?} of {name} has {least}, dark: {dark}");
            }
        }
    }

    #[test]
    fn a_colour_that_follows_the_pointer_is_another_theme_each_time_and_none_is_kept() {
        let nord = PALETTES[3].colours(true);
        let numbers = |step: u32| Theme::chosen(Some(nord.with(Role::Accent, step)), true, 0).number();
        let all: std::collections::HashSet<_> = (0..500).map(numbers).collect();
        assert_eq!((all.len(), numbers(7)), (500, numbers(7)), "what is laid out with one is laid out again");
        assert!(Theme::chosen(Some(nord), true, 0) == nord.theme(true));
    }

    #[test]
    fn what_a_person_changes_leads_what_depends_on_it() {
        let nord = PALETTES[3].colours(true);
        let edited = nord.with(Role::Surface, 0xff_ff_ff);
        assert_ne!(edited.theme(true).card, nord.theme(true).card);
        assert_eq!(edited.theme(true).hover, nord.theme(true).hover, "the frame leads this one");
        assert!(edited.contrast() < READABLE);
        assert!(edited.readable().contrast() >= READABLE);
    }

    /// The colours of Boite are written by hand: those worked out of them are close.
    #[test]
    fn the_colours_of_boite_are_worked_out_the_same() {
        for dark in [true, false] {
            let (own, made) = (Theme::plain(dark, super::super::ACCENT), Colours::own(dark, 1).theme(dark));
            for (one, other) in [
                (own.card, made.card),
                (own.said, made.said),
                (own.gone, made.gone),
                (own.come, made.come),
                (own.suggestion, made.suggestion),
                (own.wave_think, made.wave_think),
                (own.wave_edit, made.wave_edit),
            ] {
                let apart = [one.r().abs_diff(other.r()), one.g().abs_diff(other.g()), one.b().abs_diff(other.b())];
                assert!(apart.iter().all(|by| *by <= 12), "{one:?} became {other:?}, dark: {dark}");
            }
        }
    }
}
