//! How the window looks: theme, accent, style, icons and bars.
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// A list of choices, saved by name. The first is the default, and a name that
/// this version doesn't know becomes the default instead of an error.
macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($item:ident $label:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
        pub enum $name { $($item),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];

            pub fn label(self) -> &'static str {
                match self { $(Self::$item => $label),+ }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::ALL[0]
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let v = Value::deserialize(d)?;
                Ok(match v.as_str() {
                    $(Some(stringify!($item)) => Self::$item,)+
                    _ => Self::default(),
                })
            }
        }
    };
}

choices!(Theme {
    Charcoal "Charcoal",
    Black "True black",
    Midnight "Midnight",
    Forest "Forest",
    Plum "Plum",
    Light "Light",
    Sand "Sand",
    Contrast "High contrast",
});
choices!(
    /// Corners, spacing and panels.
    Style { Studio "Studio", Sharp "Sharp", Round "Round", Outline "Outline" });
choices!(IconSet { Outline "Outline", Filled "Filled", TwoTone "Two-tone", Bold "Bold", Fine "Fine" });
choices!(
    /// The moving bars next to the faders.
    Bars { Segments "Segments", Smooth "Smooth", Gradient "Gradient", Line "Thin line", Dots "Dots" });
choices!(
    /// The equalizer graph.
    EqLook { Filled "Filled curve", Curve "Curve only", Bars "Bars", Spectrum "Live bars", Lamps "Live lamps" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub theme: Theme,
    /// Instead of the theme's own.
    #[serde(deserialize_with = "or_none")]
    pub accent: Option<[u8; 3]>,
    pub style: Style,
    pub icons: IconSet,
    pub bars: Bars,
    pub eq: EqLook,
}

fn or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[u8; 3]>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_are_saved_and_anything_unknown_becomes_the_default() {
        for theme in Theme::ALL {
            for (i, icons) in IconSet::ALL.iter().enumerate() {
                let l = Looks { theme: *theme, icons: *icons, accent: Some([1, 2, 3]), style: Style::ALL[i % 4], bars: Bars::ALL[i], eq: EqLook::ALL[i] };
                assert_eq!(serde_json::from_str::<Looks>(&serde_json::to_string(&l).unwrap()).unwrap(), l);
            }
        }
        let odd = r#"{"theme":"Neon","icons":7,"bars":null,"accent":"red","style":"Sharp","more":1}"#;
        assert_eq!(serde_json::from_str::<Looks>(odd).unwrap(), Looks { style: Style::Sharp, ..Default::default() });
        // A file from before there were any.
        let c = crate::config::Config::read(r#"{"format":2}"#).unwrap().0;
        assert_eq!(c.looks, Looks::default());
    }
}
