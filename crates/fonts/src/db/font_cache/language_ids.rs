//! Windows language IDs of the OpenType `name` table language tags.
//!
//! `fontdb::FaceInfo::families` pairs every family name with the [`Language`] of the
//! `name` record it came from. fontdb builds that value with its private
//! `Language::windows_language(language_id)` and exposes no inverse, so the persistent
//! font index has to keep the identifier the `name` table itself stores: the Windows
//! language ID (LCID) of a platform 3 (Windows) name record.
//!
//! OpenType `name` table, `languageID` field:
//! <https://learn.microsoft.com/typography/opentype/spec/name#windows-language-ids>
//! (`0x0409` English (US), `0x0411` Japanese, `0x0804` Chinese (PRC), ...).
//!
//! [`TABLE`] is a copy of the list fontdb 0.24 uses, in the same order it declares the
//! variants: fontdb resolves `Language::primary_language()`/`region()` by indexing that
//! list with the enum discriminant. The index file's magic is bumped whenever this
//! layout or table changes, so an index written by another fontdb version is discarded
//! instead of being decoded with the wrong tags.

use fontdb::Language;

/// Windows language ID of `language`, or 0 (`Language::Unknown`) when the value is not
/// in the list fontdb 0.24 can produce.
pub(super) fn code(language: Language) -> u16 {
    TABLE
        .iter()
        .find(|(_, entry)| *entry == language)
        .map_or(0, |(code, _)| *code)
}

/// [`Language`] of the Windows language ID `code`; unknown IDs degrade to
/// `Language::Unknown` instead of failing the whole cache read.
pub(super) fn language(code: u16) -> Language {
    TABLE
        .iter()
        .find(|(id, _)| *id == code)
        .map_or(Language::Unknown, |(_, language)| *language)
}

#[rustfmt::skip]
static TABLE: &[(u16, Language)] = &[
    (0x0000, Language::Unknown), (0x0436, Language::Afrikaans_SouthAfrica), (0x041C, Language::Albanian_Albania),
    (0x0484, Language::Alsatian_France), (0x045E, Language::Amharic_Ethiopia), (0x1401, Language::Arabic_Algeria),
    (0x3C01, Language::Arabic_Bahrain), (0x0C01, Language::Arabic_Egypt), (0x0801, Language::Arabic_Iraq),
    (0x2C01, Language::Arabic_Jordan), (0x3401, Language::Arabic_Kuwait), (0x3001, Language::Arabic_Lebanon),
    (0x1001, Language::Arabic_Libya), (0x1801, Language::Arabic_Morocco), (0x2001, Language::Arabic_Oman),
    (0x4001, Language::Arabic_Qatar), (0x0401, Language::Arabic_SaudiArabia), (0x2801, Language::Arabic_Syria),
    (0x1C01, Language::Arabic_Tunisia), (0x3801, Language::Arabic_UAE), (0x2401, Language::Arabic_Yemen),
    (0x042B, Language::Armenian_Armenia), (0x044D, Language::Assamese_India), (0x082C, Language::Azeri_Cyrillic_Azerbaijan),
    (0x042C, Language::Azeri_Latin_Azerbaijan), (0x046D, Language::Bashkir_Russia), (0x042D, Language::Basque_Basque),
    (0x0423, Language::Belarusian_Belarus), (0x0845, Language::Bengali_Bangladesh), (0x0445, Language::Bengali_India),
    (0x201A, Language::Bosnian_Cyrillic_BosniaAndHerzegovina), (0x141A, Language::Bosnian_Latin_BosniaAndHerzegovina), (0x047E, Language::Breton_France),
    (0x0402, Language::Bulgarian_Bulgaria), (0x0403, Language::Catalan_Catalan), (0x0C04, Language::Chinese_HongKongSAR),
    (0x1404, Language::Chinese_MacaoSAR), (0x0804, Language::Chinese_PeoplesRepublicOfChina), (0x1004, Language::Chinese_Singapore),
    (0x0404, Language::Chinese_Taiwan), (0x0483, Language::Corsican_France), (0x041A, Language::Croatian_Croatia),
    (0x101A, Language::Croatian_Latin_BosniaAndHerzegovina), (0x0405, Language::Czech_CzechRepublic), (0x0406, Language::Danish_Denmark),
    (0x048C, Language::Dari_Afghanistan), (0x0465, Language::Divehi_Maldives), (0x0813, Language::Dutch_Belgium),
    (0x0413, Language::Dutch_Netherlands), (0x0C09, Language::English_Australia), (0x2809, Language::English_Belize),
    (0x1009, Language::English_Canada), (0x2409, Language::English_Caribbean), (0x4009, Language::English_India),
    (0x1809, Language::English_Ireland), (0x2009, Language::English_Jamaica), (0x4409, Language::English_Malaysia),
    (0x1409, Language::English_NewZealand), (0x3409, Language::English_RepublicOfThePhilippines), (0x4809, Language::English_Singapore),
    (0x1C09, Language::English_SouthAfrica), (0x2C09, Language::English_TrinidadAndTobago), (0x0809, Language::English_UnitedKingdom),
    (0x0409, Language::English_UnitedStates), (0x3009, Language::English_Zimbabwe), (0x0425, Language::Estonian_Estonia),
    (0x0438, Language::Faroese_FaroeIslands), (0x0464, Language::Filipino_Philippines), (0x040B, Language::Finnish_Finland),
    (0x080C, Language::French_Belgium), (0x0C0C, Language::French_Canada), (0x040C, Language::French_France),
    (0x140c, Language::French_Luxembourg), (0x180C, Language::French_PrincipalityOfMonaco), (0x100C, Language::French_Switzerland),
    (0x0462, Language::Frisian_Netherlands), (0x0456, Language::Galician_Galician), (0x0437, Language::Georgian_Georgia),
    (0x0C07, Language::German_Austria), (0x0407, Language::German_Germany), (0x1407, Language::German_Liechtenstein),
    (0x1007, Language::German_Luxembourg), (0x0807, Language::German_Switzerland), (0x0408, Language::Greek_Greece),
    (0x046F, Language::Greenlandic_Greenland), (0x0447, Language::Gujarati_India), (0x0468, Language::Hausa_Latin_Nigeria),
    (0x040D, Language::Hebrew_Israel), (0x0439, Language::Hindi_India), (0x040E, Language::Hungarian_Hungary),
    (0x040F, Language::Icelandic_Iceland), (0x0470, Language::Igbo_Nigeria), (0x0421, Language::Indonesian_Indonesia),
    (0x045D, Language::Inuktitut_Canada), (0x085D, Language::Inuktitut_Latin_Canada), (0x083C, Language::Irish_Ireland),
    (0x0434, Language::isiXhosa_SouthAfrica), (0x0435, Language::isiZulu_SouthAfrica), (0x0410, Language::Italian_Italy),
    (0x0810, Language::Italian_Switzerland), (0x0411, Language::Japanese_Japan), (0x044B, Language::Kannada_India),
    (0x043F, Language::Kazakh_Kazakhstan), (0x0453, Language::Khmer_Cambodia), (0x0486, Language::Kiche_Guatemala),
    (0x0487, Language::Kinyarwanda_Rwanda), (0x0441, Language::Kiswahili_Kenya), (0x0457, Language::Konkani_India),
    (0x0412, Language::Korean_Korea), (0x0440, Language::Kyrgyz_Kyrgyzstan), (0x0454, Language::Lao_LaoPDR),
    (0x0426, Language::Latvian_Latvia), (0x0427, Language::Lithuanian_Lithuania), (0x082E, Language::LowerSorbian_Germany),
    (0x046E, Language::Luxembourgish_Luxembourg), (0x042F, Language::Macedonian_NorthMacedonia), (0x083E, Language::Malay_BruneiDarussalam),
    (0x043E, Language::Malay_Malaysia), (0x044C, Language::Malayalam_India), (0x043A, Language::Maltese_Malta),
    (0x0481, Language::Maori_NewZealand), (0x047A, Language::Mapudungun_Chile), (0x044E, Language::Marathi_India),
    (0x047C, Language::Mohawk_Mohawk), (0x0450, Language::Mongolian_Cyrillic_Mongolia), (0x0850, Language::Mongolian_Traditional_PeoplesRepublicOfChina),
    (0x0461, Language::Nepali_Nepal), (0x0414, Language::Norwegian_Bokmal_Norway), (0x0814, Language::Norwegian_Nynorsk_Norway),
    (0x0482, Language::Occitan_France), (0x0448, Language::Odia_India), (0x0463, Language::Pashto_Afghanistan),
    (0x0415, Language::Polish_Poland), (0x0416, Language::Portuguese_Brazil), (0x0816, Language::Portuguese_Portugal),
    (0x0446, Language::Punjabi_India), (0x046B, Language::Quechua_Bolivia), (0x086B, Language::Quechua_Ecuador),
    (0x0C6B, Language::Quechua_Peru), (0x0418, Language::Romanian_Romania), (0x0417, Language::Romansh_Switzerland),
    (0x0419, Language::Russian_Russia), (0x243B, Language::Sami_Inari_Finland), (0x103B, Language::Sami_Lule_Norway),
    (0x143B, Language::Sami_Lule_Sweden), (0x0C3B, Language::Sami_Northern_Finland), (0x043B, Language::Sami_Northern_Norway),
    (0x083B, Language::Sami_Northern_Sweden), (0x203B, Language::Sami_Skolt_Finland), (0x183B, Language::Sami_Southern_Norway),
    (0x1C3B, Language::Sami_Southern_Sweden), (0x044F, Language::Sanskrit_India), (0x1C1A, Language::Serbian_Cyrillic_BosniaAndHerzegovina),
    (0x0C1A, Language::Serbian_Cyrillic_Serbia), (0x181A, Language::Serbian_Latin_BosniaAndHerzegovina), (0x081A, Language::Serbian_Latin_Serbia),
    (0x046C, Language::SesothoSaLeboa_SouthAfrica), (0x0432, Language::Setswana_SouthAfrica), (0x045B, Language::Sinhala_SriLanka),
    (0x041B, Language::Slovak_Slovakia), (0x0424, Language::Slovenian_Slovenia), (0x2C0A, Language::Spanish_Argentina),
    (0x400A, Language::Spanish_Bolivia), (0x340A, Language::Spanish_Chile), (0x240A, Language::Spanish_Colombia),
    (0x140A, Language::Spanish_CostaRica), (0x1C0A, Language::Spanish_DominicanRepublic), (0x300A, Language::Spanish_Ecuador),
    (0x440A, Language::Spanish_ElSalvador), (0x100A, Language::Spanish_Guatemala), (0x480A, Language::Spanish_Honduras),
    (0x080A, Language::Spanish_Mexico), (0x4C0A, Language::Spanish_Nicaragua), (0x180A, Language::Spanish_Panama),
    (0x3C0A, Language::Spanish_Paraguay), (0x280A, Language::Spanish_Peru), (0x500A, Language::Spanish_PuertoRico),
    (0x0C0A, Language::Spanish_ModernSort_Spain), (0x040A, Language::Spanish_TraditionalSort_Spain), (0x540A, Language::Spanish_UnitedStates),
    (0x380A, Language::Spanish_Uruguay), (0x200A, Language::Spanish_Venezuela), (0x081D, Language::Swedish_Finland),
    (0x041D, Language::Swedish_Sweden), (0x045A, Language::Syriac_Syria), (0x0428, Language::Tajik_Cyrillic_Tajikistan),
    (0x085F, Language::Tamazight_Latin_Algeria), (0x0449, Language::Tamil_India), (0x0444, Language::Tatar_Russia),
    (0x044A, Language::Telugu_India), (0x041E, Language::Thai_Thailand), (0x0451, Language::Tibetan_PRC),
    (0x041F, Language::Turkish_Turkey), (0x0442, Language::Turkmen_Turkmenistan), (0x0480, Language::Uighur_PRC),
    (0x0422, Language::Ukrainian_Ukraine), (0x042E, Language::UpperSorbian_Germany), (0x0420, Language::Urdu_IslamicRepublicOfPakistan),
    (0x0843, Language::Uzbek_Cyrillic_Uzbekistan), (0x0443, Language::Uzbek_Latin_Uzbekistan), (0x042A, Language::Vietnamese_Vietnam),
    (0x0452, Language::Welsh_UnitedKingdom), (0x0488, Language::Wolof_Senegal), (0x0485, Language::Yakut_Russia),
    (0x0478, Language::Yi_PRC), (0x046A, Language::Yoruba_Nigeria),
];
