//! Meilensteine und Badges (Gamification): Schwellen für gesammelte Beleidigungen,
//! positive Nachrichten, Spiele und saubere Spiele. Die Statistikseite und die Karten
//! rechnen mit denselben Stufen (web/index.html, web/karte.html).

use crate::store::Spiel;

/// Stufen für Nachrichten (Beleidigungen, positive Nachrichten).
pub const STUFEN: &[u64] = &[10, 20, 30, 50, 100, 200, 500, 1000, 2000, 5000, 10_000, 20_000, 50_000, 100_000];
/// Stufen für Spiele und saubere Spiele.
pub const SPIEL_STUFEN: &[u64] = &[1, 5, 10, 25, 50, 100, 250, 500, 1000];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Stand {
    pub beleidigungen: u64,
    pub positiv: u64,
    pub spiele: u64,
    /// Abgeschlossene Spiele ohne toxische Nachricht.
    pub saubere: u64,
}

/// Ein erreichtes Badge, z. B. art "insults", stufe 50.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    pub art: &'static str,
    pub stufe: u64,
}

impl Badge {
    /// Kennung für Dateinamen und die Karten-Seite, z. B. "insults-50".
    pub fn kennung(&self) -> String {
        format!("{}-{}", self.art, self.stufe)
    }

    pub fn text(&self) -> String {
        let n = self.stufe;
        match (self.art, n) {
            ("insults", 1) => "1 insult collected".into(),
            ("insults", _) => format!("{n} insults collected"),
            ("positive", 1) => "1 positive message".into(),
            ("positive", _) => format!("{n} positive messages"),
            ("games", 1) => "1 game tracked".into(),
            ("games", _) => format!("{n} games tracked"),
            ("clean", 1) => "1 clean game".into(),
            _ => format!("{n} clean games"),
        }
    }
}

/// Gültige Badge-Kennung ("insults-50" usw.), damit nur bekannte Werte in URLs landen.
pub fn gueltige_kennung(k: &str) -> bool {
    let Some((art, stufe)) = k.split_once('-') else { return false };
    let Ok(stufe) = stufe.parse::<u64>() else { return false };
    match art {
        "insults" | "positive" => STUFEN.contains(&stufe),
        "games" | "clean" => SPIEL_STUFEN.contains(&stufe),
        _ => false,
    }
}

impl Stand {
    /// Feldweises Maximum (Höchststand).
    pub fn max(&self, o: &Stand) -> Stand {
        Stand {
            beleidigungen: self.beleidigungen.max(o.beleidigungen),
            positiv: self.positiv.max(o.positiv),
            spiele: self.spiele.max(o.spiele),
            saubere: self.saubere.max(o.saubere),
        }
    }
}

pub fn stand(spiele: &[Spiel]) -> Stand {
    let mut st = Stand::default();
    for s in spiele {
        let z = s.zaehler();
        st.beleidigungen += z.toxisch as u64;
        st.positiv += z.positiv as u64;
        if s.ergebnis.as_deref() == Some("abgebrochen") {
            continue;
        }
        st.spiele += 1;
        // Sauber: abgeschlossen, alles bewertet, mindestens eine Nachricht gelesen, nichts Toxisches.
        if s.ende_ms.is_some() && z.toxisch == 0 && z.offen == 0 && z.positiv + z.negativ + z.neutral > 0 {
            st.saubere += 1;
        }
    }
    st
}

/// Badges, die zwischen zwei Ständen erreicht wurden.
pub fn neu_erreicht(vorher: &Stand, jetzt: &Stand) -> Vec<Badge> {
    let arten: [(u64, u64, &[u64], &'static str); 4] = [
        (vorher.beleidigungen, jetzt.beleidigungen, STUFEN, "insults"),
        (vorher.positiv, jetzt.positiv, STUFEN, "positive"),
        (vorher.spiele, jetzt.spiele, SPIEL_STUFEN, "games"),
        (vorher.saubere, jetzt.saubere, SPIEL_STUFEN, "clean"),
    ];
    let mut aus = Vec::new();
    for (alt, neu, stufen, art) in arten {
        for &stufe in stufen {
            if alt < stufe && neu >= stufe {
                aus.push(Badge { art, stufe });
            }
        }
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schwellen() {
        let a = Stand { beleidigungen: 9, positiv: 19, spiele: 0, saubere: 0 };
        let b = Stand { beleidigungen: 21, positiv: 19, spiele: 1, saubere: 0 };
        let texte: Vec<String> = neu_erreicht(&a, &b).iter().map(|b| b.text()).collect();
        assert_eq!(texte, ["10 insults collected", "20 insults collected", "1 game tracked"]);
        assert!(neu_erreicht(&b, &b).is_empty());
        // Kurzer Rückgang und Wiederanstieg: mit Höchststand kein zweites Badge.
        let delle = Stand { beleidigungen: 19, ..b };
        let hoch = b.max(&delle);
        assert!(neu_erreicht(&hoch, &b).is_empty());
    }

    #[test]
    fn kennungen() {
        assert!(gueltige_kennung("insults-50"));
        assert!(gueltige_kennung("clean-25"));
        assert!(!gueltige_kennung("insults-51"));
        assert!(!gueltige_kennung("x-10"));
        assert!(!gueltige_kennung("insults-50&a=b"));
    }
}
