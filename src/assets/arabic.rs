//! Arabic shaping, matching 26.3's ICU `ArabicShaping` pass.
//!
//! `FormattedBidiReorder` hands every string through `ArabicShaping(8)` before
//! bidi (`LETTERS_SHAPE`, `LENGTH_GROW_SHRINK`): letters become the joined
//! presentation forms in U+FE70..U+FEFF, and a lam-alef pair collapses into
//! its single ligature glyph. Drawing the logical code points instead shows a
//! row of isolated letters, which is what made Arabic labels look cramped.
//!
//! The joining types and the four forms are the tables from ICU4J 78.3 (the
//! jar 26.3 ships), so the output matches the game rather than an
//! approximation of the joining rules. Only the standard Arabic block has a
//! presentation form; Persian/Urdu letters such as U+06CC stay in their base
//! form, exactly as they do in vanilla.

use std::borrow::Cow;

/// `Joining_Type`: how a letter connects to its neighbours.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Joining {
    Dual,
    Right,
    /// Tatweel: joins on both sides but is drawn as itself.
    JoinCausing,
}

/// Shape a run of Arabic text into its presentation forms.
pub fn shape(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|ch| info(ch).is_some()) {
        return Cow::Borrowed(text);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        // ICU turns lam + alef into one ligature codepoint, so the string gets
        // one character shorter; the alef is consumed by the pair.
        if ch == '\u{0644}' {
            if let Some(&alef) = chars.get(index + 1) {
                if let Some(ligature) = lam_alef(alef, connects_before(&chars, index)) {
                    out.push(ligature);
                    index += 2;
                    continue;
                }
            }
        }
        match info(ch) {
            Some((kind, forms)) => out.push(form(
                ch,
                kind,
                forms,
                connects_before(&chars, index),
                connects_after(&chars, index),
            )),
            None => out.push(ch),
        }
        index += 1;
    }
    Cow::Owned(out)
}

/// A letter's joining type and presentation forms (isolated, final, initial,
/// medial). Transparent marks and non-joining characters have no entry.
fn info(ch: char) -> Option<(Joining, Option<&'static [char; 4]>)> {
    let index = JOINING.binary_search_by_key(&ch, |entry| entry.0).ok()?;
    let kind = JOINING[index].1;
    let forms = FORMS
        .binary_search_by_key(&ch, |entry| entry.0)
        .ok()
        .map(|index| &FORMS[index].1);
    Some((kind, forms))
}

fn joins_previous(kind: Joining) -> bool {
    matches!(kind, Joining::Dual | Joining::Right | Joining::JoinCausing)
}

fn joins_next(kind: Joining) -> bool {
    matches!(kind, Joining::Dual | Joining::JoinCausing)
}

/// True when the closest non-transparent character before `index` can connect
/// forward into it.
fn connects_before(chars: &[char], index: usize) -> bool {
    for &ch in chars[..index].iter().rev() {
        if is_transparent(ch) {
            continue;
        }
        return matches!(info(ch), Some((kind, _)) if joins_next(kind));
    }
    false
}

/// True when the closest non-transparent character after `index` can connect
/// back to it.
fn connects_after(chars: &[char], index: usize) -> bool {
    for &ch in &chars[index + 1..] {
        if is_transparent(ch) {
            continue;
        }
        return matches!(info(ch), Some((kind, _)) if joins_previous(kind));
    }
    false
}

fn form(
    ch: char,
    kind: Joining,
    forms: Option<&[char; 4]>,
    previous: bool,
    next: bool,
) -> char {
    let Some(forms) = forms else {
        return ch;
    };
    let index = match kind {
        Joining::Dual => match (previous, next) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        },
        Joining::Right if previous => 1,
        Joining::Right | Joining::JoinCausing => 0,
    };
    forms[index]
}

/// `ArabicShaping`'s lam-alef ligatures (U+FEF5..U+FEFC), chosen by the alef
/// variant and whether the lam itself connects to a previous letter.
fn lam_alef(alef: char, previous: bool) -> Option<char> {
    let (isolated, final_form) = match alef {
        '\u{0622}' => ('\u{FEF5}', '\u{FEF6}'),
        '\u{0623}' => ('\u{FEF7}', '\u{FEF8}'),
        '\u{0625}' => ('\u{FEF9}', '\u{FEFA}'),
        '\u{0627}' => ('\u{FEFB}', '\u{FEFC}'),
        _ => return None,
    };
    Some(if previous { final_form } else { isolated })
}

fn is_transparent(ch: char) -> bool {
    let cp = ch as u32;
    TRANSPARENT
        .iter()
        .any(|&(first, last)| (first..=last).contains(&cp))
}

// joins 369, forms 35
const JOINING: &[(char, Joining)] = &[
    ('\u{0620}', Joining::Dual),
    ('\u{0622}', Joining::Right),
    ('\u{0623}', Joining::Right),
    ('\u{0624}', Joining::Right),
    ('\u{0625}', Joining::Right),
    ('\u{0626}', Joining::Dual),
    ('\u{0627}', Joining::Right),
    ('\u{0628}', Joining::Dual),
    ('\u{0629}', Joining::Right),
    ('\u{062A}', Joining::Dual),
    ('\u{062B}', Joining::Dual),
    ('\u{062C}', Joining::Dual),
    ('\u{062D}', Joining::Dual),
    ('\u{062E}', Joining::Dual),
    ('\u{062F}', Joining::Right),
    ('\u{0630}', Joining::Right),
    ('\u{0631}', Joining::Right),
    ('\u{0632}', Joining::Right),
    ('\u{0633}', Joining::Dual),
    ('\u{0634}', Joining::Dual),
    ('\u{0635}', Joining::Dual),
    ('\u{0636}', Joining::Dual),
    ('\u{0637}', Joining::Dual),
    ('\u{0638}', Joining::Dual),
    ('\u{0639}', Joining::Dual),
    ('\u{063A}', Joining::Dual),
    ('\u{063B}', Joining::Dual),
    ('\u{063C}', Joining::Dual),
    ('\u{063D}', Joining::Dual),
    ('\u{063E}', Joining::Dual),
    ('\u{063F}', Joining::Dual),
    ('\u{0640}', Joining::JoinCausing),
    ('\u{0641}', Joining::Dual),
    ('\u{0642}', Joining::Dual),
    ('\u{0643}', Joining::Dual),
    ('\u{0644}', Joining::Dual),
    ('\u{0645}', Joining::Dual),
    ('\u{0646}', Joining::Dual),
    ('\u{0647}', Joining::Dual),
    ('\u{0648}', Joining::Right),
    ('\u{0649}', Joining::Dual),
    ('\u{064A}', Joining::Dual),
    ('\u{066E}', Joining::Dual),
    ('\u{066F}', Joining::Dual),
    ('\u{0671}', Joining::Right),
    ('\u{0672}', Joining::Right),
    ('\u{0673}', Joining::Right),
    ('\u{0675}', Joining::Right),
    ('\u{0676}', Joining::Right),
    ('\u{0677}', Joining::Right),
    ('\u{0678}', Joining::Dual),
    ('\u{0679}', Joining::Dual),
    ('\u{067A}', Joining::Dual),
    ('\u{067B}', Joining::Dual),
    ('\u{067C}', Joining::Dual),
    ('\u{067D}', Joining::Dual),
    ('\u{067E}', Joining::Dual),
    ('\u{067F}', Joining::Dual),
    ('\u{0680}', Joining::Dual),
    ('\u{0681}', Joining::Dual),
    ('\u{0682}', Joining::Dual),
    ('\u{0683}', Joining::Dual),
    ('\u{0684}', Joining::Dual),
    ('\u{0685}', Joining::Dual),
    ('\u{0686}', Joining::Dual),
    ('\u{0687}', Joining::Dual),
    ('\u{0688}', Joining::Right),
    ('\u{0689}', Joining::Right),
    ('\u{068A}', Joining::Right),
    ('\u{068B}', Joining::Right),
    ('\u{068C}', Joining::Right),
    ('\u{068D}', Joining::Right),
    ('\u{068E}', Joining::Right),
    ('\u{068F}', Joining::Right),
    ('\u{0690}', Joining::Right),
    ('\u{0691}', Joining::Right),
    ('\u{0692}', Joining::Right),
    ('\u{0693}', Joining::Right),
    ('\u{0694}', Joining::Right),
    ('\u{0695}', Joining::Right),
    ('\u{0696}', Joining::Right),
    ('\u{0697}', Joining::Right),
    ('\u{0698}', Joining::Right),
    ('\u{0699}', Joining::Right),
    ('\u{069A}', Joining::Dual),
    ('\u{069B}', Joining::Dual),
    ('\u{069C}', Joining::Dual),
    ('\u{069D}', Joining::Dual),
    ('\u{069E}', Joining::Dual),
    ('\u{069F}', Joining::Dual),
    ('\u{06A0}', Joining::Dual),
    ('\u{06A1}', Joining::Dual),
    ('\u{06A2}', Joining::Dual),
    ('\u{06A3}', Joining::Dual),
    ('\u{06A4}', Joining::Dual),
    ('\u{06A5}', Joining::Dual),
    ('\u{06A6}', Joining::Dual),
    ('\u{06A7}', Joining::Dual),
    ('\u{06A8}', Joining::Dual),
    ('\u{06A9}', Joining::Dual),
    ('\u{06AA}', Joining::Dual),
    ('\u{06AB}', Joining::Dual),
    ('\u{06AC}', Joining::Dual),
    ('\u{06AD}', Joining::Dual),
    ('\u{06AE}', Joining::Dual),
    ('\u{06AF}', Joining::Dual),
    ('\u{06B0}', Joining::Dual),
    ('\u{06B1}', Joining::Dual),
    ('\u{06B2}', Joining::Dual),
    ('\u{06B3}', Joining::Dual),
    ('\u{06B4}', Joining::Dual),
    ('\u{06B5}', Joining::Dual),
    ('\u{06B6}', Joining::Dual),
    ('\u{06B7}', Joining::Dual),
    ('\u{06B8}', Joining::Dual),
    ('\u{06B9}', Joining::Dual),
    ('\u{06BA}', Joining::Dual),
    ('\u{06BB}', Joining::Dual),
    ('\u{06BC}', Joining::Dual),
    ('\u{06BD}', Joining::Dual),
    ('\u{06BE}', Joining::Dual),
    ('\u{06BF}', Joining::Dual),
    ('\u{06C0}', Joining::Right),
    ('\u{06C1}', Joining::Dual),
    ('\u{06C2}', Joining::Dual),
    ('\u{06C3}', Joining::Right),
    ('\u{06C4}', Joining::Right),
    ('\u{06C5}', Joining::Right),
    ('\u{06C6}', Joining::Right),
    ('\u{06C7}', Joining::Right),
    ('\u{06C8}', Joining::Right),
    ('\u{06C9}', Joining::Right),
    ('\u{06CA}', Joining::Right),
    ('\u{06CB}', Joining::Right),
    ('\u{06CC}', Joining::Dual),
    ('\u{06CD}', Joining::Right),
    ('\u{06CE}', Joining::Dual),
    ('\u{06CF}', Joining::Right),
    ('\u{06D0}', Joining::Dual),
    ('\u{06D1}', Joining::Dual),
    ('\u{06D2}', Joining::Right),
    ('\u{06D3}', Joining::Right),
    ('\u{06D5}', Joining::Right),
    ('\u{06EE}', Joining::Right),
    ('\u{06EF}', Joining::Right),
    ('\u{06FA}', Joining::Dual),
    ('\u{06FB}', Joining::Dual),
    ('\u{06FC}', Joining::Dual),
    ('\u{06FF}', Joining::Dual),
    ('\u{0710}', Joining::Right),
    ('\u{0712}', Joining::Dual),
    ('\u{0713}', Joining::Dual),
    ('\u{0714}', Joining::Dual),
    ('\u{0715}', Joining::Right),
    ('\u{0716}', Joining::Right),
    ('\u{0717}', Joining::Right),
    ('\u{0718}', Joining::Right),
    ('\u{0719}', Joining::Right),
    ('\u{071A}', Joining::Dual),
    ('\u{071B}', Joining::Dual),
    ('\u{071C}', Joining::Dual),
    ('\u{071D}', Joining::Dual),
    ('\u{071E}', Joining::Right),
    ('\u{071F}', Joining::Dual),
    ('\u{0720}', Joining::Dual),
    ('\u{0721}', Joining::Dual),
    ('\u{0722}', Joining::Dual),
    ('\u{0723}', Joining::Dual),
    ('\u{0724}', Joining::Dual),
    ('\u{0725}', Joining::Dual),
    ('\u{0726}', Joining::Dual),
    ('\u{0727}', Joining::Dual),
    ('\u{0728}', Joining::Right),
    ('\u{0729}', Joining::Dual),
    ('\u{072A}', Joining::Right),
    ('\u{072B}', Joining::Dual),
    ('\u{072C}', Joining::Right),
    ('\u{072D}', Joining::Dual),
    ('\u{072E}', Joining::Dual),
    ('\u{072F}', Joining::Right),
    ('\u{074D}', Joining::Right),
    ('\u{074E}', Joining::Dual),
    ('\u{074F}', Joining::Dual),
    ('\u{0750}', Joining::Dual),
    ('\u{0751}', Joining::Dual),
    ('\u{0752}', Joining::Dual),
    ('\u{0753}', Joining::Dual),
    ('\u{0754}', Joining::Dual),
    ('\u{0755}', Joining::Dual),
    ('\u{0756}', Joining::Dual),
    ('\u{0757}', Joining::Dual),
    ('\u{0758}', Joining::Dual),
    ('\u{0759}', Joining::Right),
    ('\u{075A}', Joining::Right),
    ('\u{075B}', Joining::Right),
    ('\u{075C}', Joining::Dual),
    ('\u{075D}', Joining::Dual),
    ('\u{075E}', Joining::Dual),
    ('\u{075F}', Joining::Dual),
    ('\u{0760}', Joining::Dual),
    ('\u{0761}', Joining::Dual),
    ('\u{0762}', Joining::Dual),
    ('\u{0763}', Joining::Dual),
    ('\u{0764}', Joining::Dual),
    ('\u{0765}', Joining::Dual),
    ('\u{0766}', Joining::Dual),
    ('\u{0767}', Joining::Dual),
    ('\u{0768}', Joining::Dual),
    ('\u{0769}', Joining::Dual),
    ('\u{076A}', Joining::Dual),
    ('\u{076B}', Joining::Right),
    ('\u{076C}', Joining::Right),
    ('\u{076D}', Joining::Dual),
    ('\u{076E}', Joining::Dual),
    ('\u{076F}', Joining::Dual),
    ('\u{0770}', Joining::Dual),
    ('\u{0771}', Joining::Right),
    ('\u{0772}', Joining::Dual),
    ('\u{0773}', Joining::Right),
    ('\u{0774}', Joining::Right),
    ('\u{0775}', Joining::Dual),
    ('\u{0776}', Joining::Dual),
    ('\u{0777}', Joining::Dual),
    ('\u{0778}', Joining::Right),
    ('\u{0779}', Joining::Right),
    ('\u{077A}', Joining::Dual),
    ('\u{077B}', Joining::Dual),
    ('\u{077C}', Joining::Dual),
    ('\u{077D}', Joining::Dual),
    ('\u{077E}', Joining::Dual),
    ('\u{077F}', Joining::Dual),
    ('\u{07CA}', Joining::Dual),
    ('\u{07CB}', Joining::Dual),
    ('\u{07CC}', Joining::Dual),
    ('\u{07CD}', Joining::Dual),
    ('\u{07CE}', Joining::Dual),
    ('\u{07CF}', Joining::Dual),
    ('\u{07D0}', Joining::Dual),
    ('\u{07D1}', Joining::Dual),
    ('\u{07D2}', Joining::Dual),
    ('\u{07D3}', Joining::Dual),
    ('\u{07D4}', Joining::Dual),
    ('\u{07D5}', Joining::Dual),
    ('\u{07D6}', Joining::Dual),
    ('\u{07D7}', Joining::Dual),
    ('\u{07D8}', Joining::Dual),
    ('\u{07D9}', Joining::Dual),
    ('\u{07DA}', Joining::Dual),
    ('\u{07DB}', Joining::Dual),
    ('\u{07DC}', Joining::Dual),
    ('\u{07DD}', Joining::Dual),
    ('\u{07DE}', Joining::Dual),
    ('\u{07DF}', Joining::Dual),
    ('\u{07E0}', Joining::Dual),
    ('\u{07E1}', Joining::Dual),
    ('\u{07E2}', Joining::Dual),
    ('\u{07E3}', Joining::Dual),
    ('\u{07E4}', Joining::Dual),
    ('\u{07E5}', Joining::Dual),
    ('\u{07E6}', Joining::Dual),
    ('\u{07E7}', Joining::Dual),
    ('\u{07E8}', Joining::Dual),
    ('\u{07E9}', Joining::Dual),
    ('\u{07EA}', Joining::Dual),
    ('\u{07FA}', Joining::JoinCausing),
    ('\u{0840}', Joining::Right),
    ('\u{0841}', Joining::Dual),
    ('\u{0842}', Joining::Dual),
    ('\u{0843}', Joining::Dual),
    ('\u{0844}', Joining::Dual),
    ('\u{0845}', Joining::Dual),
    ('\u{0846}', Joining::Right),
    ('\u{0847}', Joining::Right),
    ('\u{0848}', Joining::Dual),
    ('\u{0849}', Joining::Right),
    ('\u{084A}', Joining::Dual),
    ('\u{084B}', Joining::Dual),
    ('\u{084C}', Joining::Dual),
    ('\u{084D}', Joining::Dual),
    ('\u{084E}', Joining::Dual),
    ('\u{084F}', Joining::Dual),
    ('\u{0850}', Joining::Dual),
    ('\u{0851}', Joining::Dual),
    ('\u{0852}', Joining::Dual),
    ('\u{0853}', Joining::Dual),
    ('\u{0854}', Joining::Right),
    ('\u{0855}', Joining::Dual),
    ('\u{0856}', Joining::Right),
    ('\u{0857}', Joining::Right),
    ('\u{0858}', Joining::Right),
    ('\u{0860}', Joining::Dual),
    ('\u{0862}', Joining::Dual),
    ('\u{0863}', Joining::Dual),
    ('\u{0864}', Joining::Dual),
    ('\u{0865}', Joining::Dual),
    ('\u{0867}', Joining::Right),
    ('\u{0868}', Joining::Dual),
    ('\u{0869}', Joining::Right),
    ('\u{086A}', Joining::Right),
    ('\u{0870}', Joining::Right),
    ('\u{0871}', Joining::Right),
    ('\u{0872}', Joining::Right),
    ('\u{0873}', Joining::Right),
    ('\u{0874}', Joining::Right),
    ('\u{0875}', Joining::Right),
    ('\u{0876}', Joining::Right),
    ('\u{0877}', Joining::Right),
    ('\u{0878}', Joining::Right),
    ('\u{0879}', Joining::Right),
    ('\u{087A}', Joining::Right),
    ('\u{087B}', Joining::Right),
    ('\u{087C}', Joining::Right),
    ('\u{087D}', Joining::Right),
    ('\u{087E}', Joining::Right),
    ('\u{087F}', Joining::Right),
    ('\u{0880}', Joining::Right),
    ('\u{0881}', Joining::Right),
    ('\u{0882}', Joining::Right),
    ('\u{0883}', Joining::JoinCausing),
    ('\u{0884}', Joining::JoinCausing),
    ('\u{0885}', Joining::JoinCausing),
    ('\u{0886}', Joining::Dual),
    ('\u{0889}', Joining::Dual),
    ('\u{088A}', Joining::Dual),
    ('\u{088B}', Joining::Dual),
    ('\u{088C}', Joining::Dual),
    ('\u{088D}', Joining::Dual),
    ('\u{088E}', Joining::Right),
    ('\u{088F}', Joining::Dual),
    ('\u{08A0}', Joining::Dual),
    ('\u{08A1}', Joining::Dual),
    ('\u{08A2}', Joining::Dual),
    ('\u{08A3}', Joining::Dual),
    ('\u{08A4}', Joining::Dual),
    ('\u{08A5}', Joining::Dual),
    ('\u{08A6}', Joining::Dual),
    ('\u{08A7}', Joining::Dual),
    ('\u{08A8}', Joining::Dual),
    ('\u{08A9}', Joining::Dual),
    ('\u{08AA}', Joining::Right),
    ('\u{08AB}', Joining::Right),
    ('\u{08AC}', Joining::Right),
    ('\u{08AE}', Joining::Right),
    ('\u{08AF}', Joining::Dual),
    ('\u{08B0}', Joining::Dual),
    ('\u{08B1}', Joining::Right),
    ('\u{08B2}', Joining::Right),
    ('\u{08B3}', Joining::Dual),
    ('\u{08B4}', Joining::Dual),
    ('\u{08B5}', Joining::Dual),
    ('\u{08B6}', Joining::Dual),
    ('\u{08B7}', Joining::Dual),
    ('\u{08B8}', Joining::Dual),
    ('\u{08B9}', Joining::Right),
    ('\u{08BA}', Joining::Dual),
    ('\u{08BB}', Joining::Dual),
    ('\u{08BC}', Joining::Dual),
    ('\u{08BD}', Joining::Dual),
    ('\u{08BE}', Joining::Dual),
    ('\u{08BF}', Joining::Dual),
    ('\u{08C0}', Joining::Dual),
    ('\u{08C1}', Joining::Dual),
    ('\u{08C2}', Joining::Dual),
    ('\u{08C3}', Joining::Dual),
    ('\u{08C4}', Joining::Dual),
    ('\u{08C5}', Joining::Dual),
    ('\u{08C6}', Joining::Dual),
    ('\u{08C7}', Joining::Dual),
    ('\u{08C8}', Joining::Dual),
];

const FORMS: &[(char, [char; 4])] = &[
    ('\u{0622}', ['\u{FE81}', '\u{FE82}', '\u{FE81}', '\u{FE82}']),
    ('\u{0623}', ['\u{FE83}', '\u{FE84}', '\u{FE83}', '\u{FE84}']),
    ('\u{0624}', ['\u{FE85}', '\u{FE86}', '\u{FE85}', '\u{FE86}']),
    ('\u{0625}', ['\u{FE87}', '\u{FE88}', '\u{FE87}', '\u{FE88}']),
    ('\u{0626}', ['\u{FE89}', '\u{FE8A}', '\u{FE8B}', '\u{FE8C}']),
    ('\u{0627}', ['\u{FE8D}', '\u{FE8E}', '\u{FE8D}', '\u{FE8E}']),
    ('\u{0628}', ['\u{FE8F}', '\u{FE90}', '\u{FE91}', '\u{FE92}']),
    ('\u{0629}', ['\u{FE93}', '\u{FE94}', '\u{FE93}', '\u{FE94}']),
    ('\u{062A}', ['\u{FE95}', '\u{FE96}', '\u{FE97}', '\u{FE98}']),
    ('\u{062B}', ['\u{FE99}', '\u{FE9A}', '\u{FE9B}', '\u{FE9C}']),
    ('\u{062C}', ['\u{FE9D}', '\u{FE9E}', '\u{FE9F}', '\u{FEA0}']),
    ('\u{062D}', ['\u{FEA1}', '\u{FEA2}', '\u{FEA3}', '\u{FEA4}']),
    ('\u{062E}', ['\u{FEA5}', '\u{FEA6}', '\u{FEA7}', '\u{FEA8}']),
    ('\u{062F}', ['\u{FEA9}', '\u{FEAA}', '\u{FEA9}', '\u{FEAA}']),
    ('\u{0630}', ['\u{FEAB}', '\u{FEAC}', '\u{FEAB}', '\u{FEAC}']),
    ('\u{0631}', ['\u{FEAD}', '\u{FEAE}', '\u{FEAD}', '\u{FEAE}']),
    ('\u{0632}', ['\u{FEAF}', '\u{FEB0}', '\u{FEAF}', '\u{FEB0}']),
    ('\u{0633}', ['\u{FEB1}', '\u{FEB2}', '\u{FEB3}', '\u{FEB4}']),
    ('\u{0634}', ['\u{FEB5}', '\u{FEB6}', '\u{FEB7}', '\u{FEB8}']),
    ('\u{0635}', ['\u{FEB9}', '\u{FEBA}', '\u{FEBB}', '\u{FEBC}']),
    ('\u{0636}', ['\u{FEBD}', '\u{FEBE}', '\u{FEBF}', '\u{FEC0}']),
    ('\u{0637}', ['\u{FEC1}', '\u{FEC2}', '\u{FEC3}', '\u{FEC4}']),
    ('\u{0638}', ['\u{FEC5}', '\u{FEC6}', '\u{FEC7}', '\u{FEC8}']),
    ('\u{0639}', ['\u{FEC9}', '\u{FECA}', '\u{FECB}', '\u{FECC}']),
    ('\u{063A}', ['\u{FECD}', '\u{FECE}', '\u{FECF}', '\u{FED0}']),
    ('\u{0641}', ['\u{FED1}', '\u{FED2}', '\u{FED3}', '\u{FED4}']),
    ('\u{0642}', ['\u{FED5}', '\u{FED6}', '\u{FED7}', '\u{FED8}']),
    ('\u{0643}', ['\u{FED9}', '\u{FEDA}', '\u{FEDB}', '\u{FEDC}']),
    ('\u{0644}', ['\u{FEDD}', '\u{FEDE}', '\u{FEDF}', '\u{FEE0}']),
    ('\u{0645}', ['\u{FEE1}', '\u{FEE2}', '\u{FEE3}', '\u{FEE4}']),
    ('\u{0646}', ['\u{FEE5}', '\u{FEE6}', '\u{FEE7}', '\u{FEE8}']),
    ('\u{0647}', ['\u{FEE9}', '\u{FEEA}', '\u{FEEB}', '\u{FEEC}']),
    ('\u{0648}', ['\u{FEED}', '\u{FEEE}', '\u{FEED}', '\u{FEEE}']),
    ('\u{0649}', ['\u{FEEF}', '\u{FEF0}', '\u{FEEF}', '\u{FEF0}']),
    ('\u{064A}', ['\u{FEF1}', '\u{FEF2}', '\u{FEF3}', '\u{FEF4}']),
];

const TRANSPARENT: &[(u32, u32)] = &[
    (0x0610, 0x061A),
    (0x061C, 0x061C),
    (0x064B, 0x065F),
    (0x0670, 0x0670),
    (0x06D6, 0x06DC),
    (0x06DF, 0x06E4),
    (0x06E7, 0x06E8),
    (0x06EA, 0x06ED),
    (0x070F, 0x070F),
    (0x0711, 0x0711),
    (0x0730, 0x074A),
    (0x07A6, 0x07B0),
    (0x07EB, 0x07F3),
    (0x07FD, 0x07FD),
    (0x0816, 0x0819),
    (0x081B, 0x0823),
    (0x0825, 0x0827),
    (0x0829, 0x082D),
    (0x0859, 0x085B),
    (0x0897, 0x089F),
    (0x08CA, 0x08E1),
    (0x08E3, 0x08FF),
];

#[cfg(test)]
mod tests {
    use super::shape;

    /// ICU's output for these strings, code point for code point.
    #[test]
    fn shapes_letters_into_joined_presentation_forms() {
        assert_eq!(shape("العربية").as_ref(), "\u{FE8D}\u{FEDF}\u{FECC}\u{FEAE}\u{FE91}\u{FEF4}\u{FE94}");
        assert_eq!(shape("بب").as_ref(), "\u{FE91}\u{FE90}");
        // A lam-alef pair becomes one ligature glyph.
        assert_eq!(shape("لا").as_ref(), "\u{FEFB}");
        assert_eq!(
            shape("السلام عليكم").as_ref(),
            "\u{FE8D}\u{FEDF}\u{FEB4}\u{FEFC}\u{FEE1} \u{FECB}\u{FEE0}\u{FEF4}\u{FEDC}\u{FEE2}"
        );
    }

    /// Letters without a Forms-B mapping stay unshaped but still affect their
    /// neighbours, exactly like `ArabicShaping`: the seen in "پاکستان" becomes
    /// medial because the unshaped kaf before it and the teh after it join.
    #[test]
    fn extended_letters_keep_their_base_form_but_still_join() {
        assert_eq!(
            shape("فارسی").as_ref(),
            "\u{FED3}\u{FE8E}\u{FEAD}\u{FEB3}\u{06CC}"
        );
        assert_eq!(
            shape("اردو (پاکستان)").as_ref(),
            "\u{FE8D}\u{FEAD}\u{FEA9}\u{FEED} (\u{067E}\u{FE8E}\u{06A9}\u{FEB4}\u{FE98}\u{FE8E}\u{FEE5})"
        );
    }

    #[test]
    fn non_arabic_text_is_left_alone() {
        assert_eq!(shape("English (US)").as_ref(), "English (US)");
        assert_eq!(shape("分别").as_ref(), "分别");
    }
}
