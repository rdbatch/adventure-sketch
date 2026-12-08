//! Static country facts for the briefing header and the plugs section: primary spoken language and
//! mains power. Facts are never researched by the model.
//! Sources: language = the most widely used language for visitors (official or majority), BCP 47 tag;
//! plugs, voltage and frequency = IEC World Plugs (https://www.iec.ch/world-plugs).
//! Every country of the country table has a row (tested).

/// `code|language|tag|plugs|volts|hz|note`
const TABLE: &str = "\
AR|Spanish|es|C,I|220|50|
AU|English|en|I|230|50|
AT|German|de|C,F|230|50|
BE|Dutch|nl|C,E|230|50|French is spoken in Brussels and the south
BO|Spanish|es|A,C|230|50|
BR|Portuguese|pt|C,N|220|60|127 V in many states, check the socket
BG|Bulgarian|bg|C,F|230|50|
KH|Khmer|km|A,C,G|230|50|
CA|English|en|A,B|120|60|
CL|Spanish|es|C,L|220|50|
CN|Mandarin Chinese|zh|A,C,I|220|50|
CO|Spanish|es|A,B|110|60|
CR|Spanish|es|A,B|120|60|
HR|Croatian|hr|C,F|230|50|
CU|Spanish|es|A,B,C,L|110|60|220 V in some hotels
CY|Greek|el|G|230|50|
CZ|Czech|cs|C,E|230|50|
DK|Danish|da|C,E,F,K|230|50|
DO|Spanish|es|A,B|120|60|
EC|Spanish|es|A,B|120|60|
EG|Arabic|ar|C,F|220|50|
SV|Spanish|es|A,B|120|60|
EE|Estonian|et|C,F|230|50|
ET|Amharic|am|C,E,F,L|220|50|
FJ|English|en|I|240|50|
FI|Finnish|fi|C,F|230|50|
FR|French|fr|C,E|230|50|
GE|Georgian|ka|C,F|220|50|
DE|German|de|C,F|230|50|
GH|English|en|D,G|230|50|
GR|Greek|el|C,F|230|50|
GT|Spanish|es|A,B|120|60|
HN|Spanish|es|A,B|120|60|
HK|Cantonese|yue|G|220|50|
HU|Hungarian|hu|C,F|230|50|
IS|Icelandic|is|C,F|230|50|
IN|Hindi|hi|C,D,M|230|50|
ID|Indonesian|id|C,F|230|50|
IE|English|en|G|230|50|
IL|Hebrew|he|C,H|230|50|
IT|Italian|it|C,F,L|230|50|
JM|English|en|A,B|110|50|
JP|Japanese|ja|A,B|100|50|50 Hz in the east (Tokyo), 60 Hz in the west (Osaka)
JO|Arabic|ar|B,C,D,F,G,J|230|50|
KZ|Kazakh|kk|C,F|220|50|Russian is widely spoken
KE|Swahili|sw|G|240|50|English is widely spoken
KR|Korean|ko|C,F|220|60|
KW|Arabic|ar|C,G|240|50|
LA|Lao|lo|A,B,C,E,F|230|50|
LV|Latvian|lv|C,F|230|50|
LB|Arabic|ar|A,B,C,D,G|230|50|
LT|Lithuanian|lt|C,F|230|50|
LU|Luxembourgish|lb|C,F|230|50|French and German are widely spoken
MO|Cantonese|yue|D,F,G,M|220|50|
MY|Malay|ms|G|240|50|
MV|Dhivehi|dv|C,D,G,J,K,L|230|50|
MT|Maltese|mt|G|230|50|English is an official language
MU|Mauritian Creole|mfe|C,G|230|50|
MX|Spanish|es|A,B|127|60|
MA|Arabic|ar|C,E|220|50|French is widely spoken
MM|Burmese|my|C,D,F,G|230|50|
NP|Nepali|ne|C,D,M|230|50|
NL|Dutch|nl|C,F|230|50|
NZ|English|en|I|230|50|
NI|Spanish|es|A,B|120|60|
NG|English|en|D,G|230|50|
NO|Norwegian|no|C,F|230|50|
OM|Arabic|ar|C,G|240|50|
PK|Urdu|ur|C,D|230|50|
PA|Spanish|es|A,B|120|60|
PY|Spanish|es|C|220|50|
PE|Spanish|es|A,B,C|220|60|
PH|Filipino|fil|A,B,C|220|60|
PL|Polish|pl|C,E|230|50|
PT|Portuguese|pt|C,F|230|50|
PR|Spanish|es|A,B|120|60|
QA|Arabic|ar|G|240|50|
RO|Romanian|ro|C,F|230|50|
RU|Russian|ru|C,F|220|50|
SA|Arabic|ar|G|230|60|
SN|French|fr|C,D,E,K|230|50|Wolof is the most spoken language
RS|Serbian|sr|C,F|230|50|
SG|English|en|G|230|50|
SK|Slovak|sk|C,E|230|50|
SI|Slovenian|sl|C,F|230|50|
ZA|English|en|C,D,M,N|230|50|
ES|Spanish|es|C,F|230|50|
LK|Sinhala|si|D,G,M|230|50|
SE|Swedish|sv|C,F|230|50|
CH|German|de|C,J|230|50|French and Italian are spoken in some regions
TW|Mandarin Chinese|zh|A,B|110|60|
TZ|Swahili|sw|D,G|230|50|
TH|Thai|th|A,B,C,F,O|230|50|
TN|Arabic|ar|C,E|230|50|
TR|Turkish|tr|C,F|230|50|
UG|English|en|G|240|50|
UA|Ukrainian|uk|C,F|230|50|
AE|Arabic|ar|C,D,G|230|50|
GB|English|en|G|230|50|
US|English|en|A,B|120|60|
UY|Spanish|es|C,F,I,L|220|50|
UZ|Uzbek|uz|C,F|220|50|
VE|Spanish|es|A,B|120|60|
VN|Vietnamese|vi|A,C,F|220|50|
ZM|English|en|C,D,G|230|50|
ZW|English|en|D,G|220|50|";

#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub language: &'static str,
    pub language_tag: &'static str,
    pub plugs: Vec<&'static str>,
    pub volts: u32,
    pub hz: u32,
    pub note: Option<&'static str>,
}

pub fn get(code: &str) -> Option<Facts> {
    TABLE.lines().find_map(|l| {
        let p: Vec<&'static str> = l.split('|').collect();
        if p.len() != 7 || p[0] != code {
            return None;
        }
        Some(Facts {
            language: p[1],
            language_tag: p[2],
            plugs: p[3].split(',').collect(),
            volts: p[4].parse().ok()?,
            hz: p[5].parse().ok()?,
            note: (!p[6].is_empty()).then_some(p[6]),
        })
    })
}

/// Unicode flag emoji (two regional indicator symbols) for an ISO2 code.
pub fn flag_emoji(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_uppercase)
        .filter_map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_country_has_facts() {
        for c in crate::countries::all() {
            let f = get(&c.code).unwrap_or_else(|| panic!("no facts for {}", c.code));
            assert!(
                !f.plugs.is_empty()
                    && f.plugs
                        .iter()
                        .all(|p| p.len() == 1 && ("A"..="O").contains(p))
            );
            assert!(
                [50, 60].contains(&f.hz) && (100..=240).contains(&f.volts),
                "{}",
                c.code
            );
            assert!(!f.language.is_empty() && f.language_tag.len() <= 3);
        }
        assert_eq!(get("JP").unwrap().volts, 100);
        assert_eq!(flag_emoji("JP"), "\u{1F1EF}\u{1F1F5}");
    }
}
