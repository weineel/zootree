use anyhow::Result;
use rand::seq::SliceRandom;

const ADJECTIVES: &[&str] = &[
    "bold", "brave", "calm", "cool", "dark", "deep", "fair", "fast", "free", "glad", "gold",
    "good", "keen", "kind", "late", "lean", "live", "long", "loud", "mild", "neat", "nice", "open",
    "pale", "pure", "rare", "rich", "safe", "slim", "soft", "sure", "tall", "thin", "true", "warm",
    "wide", "wild", "wise", "young", "keen",
];

const NOUNS: &[&str] = &[
    "arch", "bark", "beam", "bird", "bolt", "cave", "clay", "cove", "dawn", "deer", "dove", "dune",
    "dust", "fern", "fire", "fish", "ford", "fox", "gate", "glen", "glow", "hawk", "hill", "jade",
    "lake", "leaf", "lion", "lynx", "mist", "moon", "moss", "oak", "owl", "palm", "peak", "pine",
    "pond", "rain", "reed", "reef", "ridge", "river", "rock", "rose", "sage", "sand", "seal",
    "snow", "star", "stone", "swan", "tide", "tree", "vale", "vine", "wave", "wind", "wolf",
    "wood", "wren",
];

pub struct NameGenerator;

impl Default for NameGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl NameGenerator {
    pub fn new() -> Self {
        Self
    }

    pub fn generate(&self) -> String {
        let mut rng = rand::thread_rng();
        let adj = ADJECTIVES.choose(&mut rng).unwrap();
        let noun = NOUNS.choose(&mut rng).unwrap();
        format!("{}-{}", adj, noun)
    }

    pub fn candidates(&self) -> impl Iterator<Item = String> + '_ {
        (0..200).map(|attempt| {
            let name = self.generate();
            if attempt < 100 {
                name
            } else {
                format!("{}-{}", name, rand::random::<u16>() % 1000)
            }
        })
    }

    pub fn generate_avoiding(&self, existing: &[String]) -> Result<String> {
        Self::select_available(self.candidates(), |name| {
            Ok(!existing.iter().any(|n| n == name))
        })
    }

    /// Every candidate, including suffixed names, passes the same fallible check.
    /// Accepts a finite sequence so allocation can be tested deterministically.
    pub fn select_available(
        candidates: impl IntoIterator<Item = String>,
        mut available: impl FnMut(&str) -> Result<bool>,
    ) -> Result<String> {
        for name in candidates {
            if available(&name)? {
                return Ok(name);
            }
        }
        anyhow::bail!("no available workspace name after checking all candidates")
    }
}
