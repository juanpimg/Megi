#![no_main]

use megi_fonts::FontDatabase;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    
    let _ = megi_fonts::web::decode_web_font(data);

    
    let mut db = FontDatabase::new();
    let _ = db.load_font_data(data.to_vec());
    let _ = db.load_font_data_family("fuzz", data.to_vec());
});
