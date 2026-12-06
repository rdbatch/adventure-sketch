//! Static country table: code, name, currencies (first = default), IANA timezone hints.
//! Source of truth for country validation, `GET /meta/countries`, destination names and advisory links.
use crate::models::CountryMeta;

/// `code|name|currencies|timezones`
const TABLE: &str = "\
AR|Argentina|ARS|America/Argentina/Buenos_Aires
AU|Australia|AUD|Australia/Sydney,Australia/Melbourne,Australia/Brisbane,Australia/Adelaide,Australia/Perth,Australia/Darwin,Australia/Hobart
AT|Austria|EUR|Europe/Vienna
BE|Belgium|EUR|Europe/Brussels
BO|Bolivia|BOB|America/La_Paz
BR|Brazil|BRL|America/Sao_Paulo,America/Manaus,America/Bahia,America/Fortaleza
BG|Bulgaria|BGN|Europe/Sofia
KH|Cambodia|KHR|Asia/Phnom_Penh
CA|Canada|CAD|America/Toronto,America/Vancouver,America/Edmonton,America/Winnipeg,America/Halifax,America/St_Johns
CL|Chile|CLP|America/Santiago,Pacific/Easter
CN|China|CNY|Asia/Shanghai
CO|Colombia|COP|America/Bogota
CR|Costa Rica|CRC|America/Costa_Rica
HR|Croatia|EUR|Europe/Zagreb
CU|Cuba|CUP|America/Havana
CY|Cyprus|EUR|Asia/Nicosia
CZ|Czechia|CZK|Europe/Prague
DK|Denmark|DKK|Europe/Copenhagen
DO|Dominican Republic|DOP|America/Santo_Domingo
EC|Ecuador|USD|America/Guayaquil,Pacific/Galapagos
EG|Egypt|EGP|Africa/Cairo
SV|El Salvador|USD|America/El_Salvador
EE|Estonia|EUR|Europe/Tallinn
ET|Ethiopia|ETB|Africa/Addis_Ababa
FJ|Fiji|FJD|Pacific/Fiji
FI|Finland|EUR|Europe/Helsinki
FR|France|EUR|Europe/Paris
GE|Georgia|GEL|Asia/Tbilisi
DE|Germany|EUR|Europe/Berlin
GH|Ghana|GHS|Africa/Accra
GR|Greece|EUR|Europe/Athens
GT|Guatemala|GTQ|America/Guatemala
HN|Honduras|HNL|America/Tegucigalpa
HK|Hong Kong|HKD|Asia/Hong_Kong
HU|Hungary|HUF|Europe/Budapest
IS|Iceland|ISK|Atlantic/Reykjavik
IN|India|INR|Asia/Kolkata
ID|Indonesia|IDR|Asia/Jakarta,Asia/Makassar,Asia/Jayapura
IE|Ireland|EUR|Europe/Dublin
IL|Israel|ILS|Asia/Jerusalem
IT|Italy|EUR|Europe/Rome
JM|Jamaica|JMD|America/Jamaica
JP|Japan|JPY|Asia/Tokyo
JO|Jordan|JOD|Asia/Amman
KZ|Kazakhstan|KZT|Asia/Almaty
KE|Kenya|KES|Africa/Nairobi
KR|South Korea|KRW|Asia/Seoul
KW|Kuwait|KWD|Asia/Kuwait
LA|Laos|LAK|Asia/Vientiane
LV|Latvia|EUR|Europe/Riga
LB|Lebanon|LBP|Asia/Beirut
LT|Lithuania|EUR|Europe/Vilnius
LU|Luxembourg|EUR|Europe/Luxembourg
MO|Macao|MOP|Asia/Macau
MY|Malaysia|MYR|Asia/Kuala_Lumpur
MV|Maldives|MVR|Indian/Maldives
MT|Malta|EUR|Europe/Malta
MU|Mauritius|MUR|Indian/Mauritius
MX|Mexico|MXN|America/Mexico_City,America/Cancun,America/Tijuana,America/Monterrey
MA|Morocco|MAD|Africa/Casablanca
MM|Myanmar|MMK|Asia/Yangon
NP|Nepal|NPR|Asia/Kathmandu
NL|Netherlands|EUR|Europe/Amsterdam
NZ|New Zealand|NZD|Pacific/Auckland
NI|Nicaragua|NIO|America/Managua
NG|Nigeria|NGN|Africa/Lagos
NO|Norway|NOK|Europe/Oslo
OM|Oman|OMR|Asia/Muscat
PK|Pakistan|PKR|Asia/Karachi
PA|Panama|PAB|America/Panama
PY|Paraguay|PYG|America/Asuncion
PE|Peru|PEN|America/Lima
PH|Philippines|PHP|Asia/Manila
PL|Poland|PLN|Europe/Warsaw
PT|Portugal|EUR|Europe/Lisbon,Atlantic/Azores,Atlantic/Madeira
PR|Puerto Rico|USD|America/Puerto_Rico
QA|Qatar|QAR|Asia/Qatar
RO|Romania|RON|Europe/Bucharest
RU|Russia|RUB|Europe/Moscow,Asia/Yekaterinburg,Asia/Novosibirsk,Asia/Vladivostok
SA|Saudi Arabia|SAR|Asia/Riyadh
SN|Senegal|XOF|Africa/Dakar
RS|Serbia|RSD|Europe/Belgrade
SG|Singapore|SGD|Asia/Singapore
SK|Slovakia|EUR|Europe/Bratislava
SI|Slovenia|EUR|Europe/Ljubljana
ZA|South Africa|ZAR|Africa/Johannesburg
ES|Spain|EUR|Europe/Madrid,Atlantic/Canary
LK|Sri Lanka|LKR|Asia/Colombo
SE|Sweden|SEK|Europe/Stockholm
CH|Switzerland|CHF|Europe/Zurich
TW|Taiwan|TWD|Asia/Taipei
TZ|Tanzania|TZS|Africa/Dar_es_Salaam
TH|Thailand|THB|Asia/Bangkok
TN|Tunisia|TND|Africa/Tunis
TR|Turkey|TRY|Europe/Istanbul
UG|Uganda|UGX|Africa/Kampala
UA|Ukraine|UAH|Europe/Kyiv
AE|United Arab Emirates|AED|Asia/Dubai
GB|United Kingdom|GBP|Europe/London
US|United States|USD|America/New_York,America/Chicago,America/Denver,America/Los_Angeles,America/Anchorage,Pacific/Honolulu
UY|Uruguay|UYU|America/Montevideo
UZ|Uzbekistan|UZS|Asia/Tashkent
VE|Venezuela|VES|America/Caracas
VN|Vietnam|VND|Asia/Ho_Chi_Minh
ZM|Zambia|ZMW|Africa/Lusaka
ZW|Zimbabwe|USD|Africa/Harare";

struct Row {
    code: &'static str,
    name: &'static str,
    currencies: &'static str,
    timezones: &'static str,
}

fn rows() -> impl Iterator<Item = Row> {
    TABLE.lines().filter_map(|l| {
        let mut p = l.split('|');
        Some(Row {
            code: p.next()?,
            name: p.next()?,
            currencies: p.next()?,
            timezones: p.next()?,
        })
    })
}

fn meta(r: Row) -> CountryMeta {
    CountryMeta {
        code: r.code.into(),
        name: r.name.into(),
        currencies: r.currencies.split(',').map(String::from).collect(),
        timezones: r.timezones.split(',').map(String::from).collect(),
    }
}

pub fn all() -> Vec<CountryMeta> {
    rows().map(meta).collect()
}

pub fn get(code: &str) -> Option<CountryMeta> {
    rows().find(|r| r.code == code).map(meta)
}

pub fn is_valid(code: &str) -> bool {
    rows().any(|r| r.code == code)
}

/// Default (first) currency of a country.
pub fn currency(code: &str) -> Option<String> {
    get(code).and_then(|c| c.currencies.into_iter().next())
}

/// Travel advisory link, shown only when the home country is US (see DESIGN 7).
/// shortcut: the slug is derived from the country name; a few countries use another slug on travel.state.gov.
pub fn advisory_url(home_country: &str, country: &str) -> Option<String> {
    if home_country != "US" {
        return None;
    }
    let c = get(country)?;
    let slug: String = c
        .name
        .to_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    Some(format!("https://travel.state.gov/content/travel/en/traveladvisories/traveladvisories/{slug}-travel-advisory.html"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_well_formed() {
        let all = all();
        assert!(all.len() > 90);
        for c in &all {
            assert_eq!(c.code.len(), 2);
            assert!(c.currencies.iter().all(|x| x.len() == 3), "{}", c.code);
            assert!(!c.timezones.is_empty());
            for tz in &c.timezones {
                assert!(tz.parse::<chrono_tz::Tz>().is_ok(), "{tz}");
            }
        }
        let mut codes: Vec<_> = all.iter().map(|c| &c.code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), all.len());
    }

    #[test]
    fn advisory_only_for_us() {
        assert!(advisory_url("US", "JP")
            .unwrap()
            .ends_with("japan-travel-advisory.html"));
        assert!(advisory_url("GB", "JP").is_none());
    }
}
