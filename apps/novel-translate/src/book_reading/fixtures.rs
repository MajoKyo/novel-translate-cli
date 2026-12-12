//! Hand-authored package fixtures from the pre-implementation oracle.
use super::zip_fixture;

pub(super) fn book(version: u8, missing: bool, conflict: bool) -> Vec<u8> {
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        (
            r###"mimetype"###,
            vec![
                0x61, 0x70, 0x70, 0x6c, 0x69, 0x63, 0x61, 0x74, 0x69, 0x6f, 0x6e, 0x2f, 0x65, 0x70,
                0x75, 0x62, 0x2b, 0x7a, 0x69, 0x70,
            ],
        ),
        (
            r###"META-INF/container.xml"###,
            vec![
                0x3c, 0x3f, 0x78, 0x6d, 0x6c, 0x20, 0x76, 0x65, 0x72, 0x73, 0x69, 0x6f, 0x6e, 0x3d,
                0x22, 0x31, 0x2e, 0x30, 0x22, 0x3f, 0x3e, 0x3c, 0x63, 0x6f, 0x6e, 0x74, 0x61, 0x69,
                0x6e, 0x65, 0x72, 0x20, 0x78, 0x6d, 0x6c, 0x6e, 0x73, 0x3d, 0x22, 0x75, 0x72, 0x6e,
                0x3a, 0x6f, 0x61, 0x73, 0x69, 0x73, 0x3a, 0x6e, 0x61, 0x6d, 0x65, 0x73, 0x3a, 0x74,
                0x63, 0x3a, 0x6f, 0x70, 0x65, 0x6e, 0x64, 0x6f, 0x63, 0x75, 0x6d, 0x65, 0x6e, 0x74,
                0x3a, 0x78, 0x6d, 0x6c, 0x6e, 0x73, 0x3a, 0x63, 0x6f, 0x6e, 0x74, 0x61, 0x69, 0x6e,
                0x65, 0x72, 0x22, 0x20, 0x76, 0x65, 0x72, 0x73, 0x69, 0x6f, 0x6e, 0x3d, 0x22, 0x31,
                0x2e, 0x30, 0x22, 0x3e, 0x3c, 0x72, 0x6f, 0x6f, 0x74, 0x66, 0x69, 0x6c, 0x65, 0x73,
                0x3e, 0x3c, 0x72, 0x6f, 0x6f, 0x74, 0x66, 0x69, 0x6c, 0x65, 0x20, 0x66, 0x75, 0x6c,
                0x6c, 0x2d, 0x70, 0x61, 0x74, 0x68, 0x3d, 0x22, 0x4f, 0x45, 0x42, 0x50, 0x53, 0x2f,
                0x70, 0x61, 0x63, 0x6b, 0x61, 0x67, 0x65, 0x2e, 0x6f, 0x70, 0x66, 0x22, 0x20, 0x6d,
                0x65, 0x64, 0x69, 0x61, 0x2d, 0x74, 0x79, 0x70, 0x65, 0x3d, 0x22, 0x61, 0x70, 0x70,
                0x6c, 0x69, 0x63, 0x61, 0x74, 0x69, 0x6f, 0x6e, 0x2f, 0x6f, 0x65, 0x62, 0x70, 0x73,
                0x2d, 0x70, 0x61, 0x63, 0x6b, 0x61, 0x67, 0x65, 0x2b, 0x78, 0x6d, 0x6c, 0x22, 0x2f,
                0x3e, 0x3c, 0x2f, 0x72, 0x6f, 0x6f, 0x74, 0x66, 0x69, 0x6c, 0x65, 0x73, 0x3e, 0x3c,
                0x2f, 0x63, 0x6f, 0x6e, 0x74, 0x61, 0x69, 0x6e, 0x65, 0x72, 0x3e,
            ],
        ),
        (
            r###"OEBPS/Images/shared.png"###,
            vec![
                0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
                0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
                0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
                0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92,
                0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
            ],
        ),
        (
            r###"OEBPS/Images/A/same.png"###,
            vec![
                0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
                0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
                0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
                0x9c, 0x63, 0x60, 0xf8, 0xcf, 0x00, 0x00, 0x02, 0x02, 0x01, 0x00, 0x7b, 0x09, 0x81,
                0x78, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
            ],
        ),
        (
            r###"OEBPS/Images/B/same.png"###,
            vec![
                0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
                0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
                0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
                0x9c, 0x63, 0x60, 0x60, 0xf8, 0x0f, 0x00, 0x01, 0x03, 0x01, 0x00, 0x08, 0x89, 0xc2,
                0xec, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
            ],
        ),
        (
            r###"OEBPS/Images/unassigned.png"###,
            vec![
                0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
                0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
                0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
                0x9c, 0x63, 0xf8, 0xff, 0x9f, 0x01, 0x00, 0x04, 0xff, 0x01, 0xff, 0x5d, 0x7d, 0x02,
                0x87, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
            ],
        ),
    ];
    match version {
        2 => {
            entries.push((r###"OEBPS/package.opf"###, r###"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:00000000-0000-0000-0000-000000000016</dc:identifier><dc:title>読書オラクル</dc:title><dc:language>ja</dc:language></metadata><manifest><item id="intro" href="Text/intro.xhtml" media-type="application/xhtml+xml"/><item id="a" href="Text/a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="Text/b.xhtml" media-type="application/xhtml+xml"/><item id="c" href="Text/c.xhtml" media-type="application/xhtml+xml"/><item id="after" href="Text/after.xhtml" media-type="application/xhtml+xml"/><item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/><item id="shared" href="Images/shared.png" media-type="image/png"/><item id="same-a" href="Images/A/same.png" media-type="image/png"/><item id="same-b" href="Images/B/same.png" media-type="image/png"/><item id="unused" href="Images/unassigned.png" media-type="image/png"/></manifest><spine toc="ncx"><itemref idref="intro"/><itemref idref="a"/><itemref idref="b"/><itemref idref="c"/><itemref idref="after"/></spine></package>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/toc.ncx"###, r###"<?xml version="1.0"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><head><meta name="dtb:uid" content="urn:uuid:00000000-0000-0000-0000-000000000016"/></head><docTitle><text>読書オラクル</text></docTitle><navMap><navPoint id="n0" playOrder="1"><navLabel><text>序章</text></navLabel><content src="Text/intro.xhtml#intro"/></navPoint><navPoint id="n1" playOrder="2"><navLabel><text>第一章　朝</text></navLabel><content src="Text/a.xhtml#c1"/></navPoint><navPoint id="n2" playOrder="3"><navLabel><text>第二章　夜</text></navLabel><content src="Text/c.xhtml#c2"/></navPoint><navPoint id="n3" playOrder="4"><navLabel><text>あとがき</text></navLabel><content src="Text/after.xhtml#after"/></navPoint></navMap></ncx>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/Text/intro.xhtml"###, r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>序章</title></head><body><h1 id="intro">序章</h1><p>朝が来る前。</p></body></html>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/Text/a.xhtml"###, r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>第一章</title></head><body><h1 id="c1">第一章　朝</h1><p>朝の一段目。</p><img src="../Images/shared.png" alt="共通の絵"/><p>朝の二段目。</p></body></html>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/Text/b.xhtml"###, r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>続き</title></head><body><p>第一章は別ファイルでも続く。</p><img src="../Images/A/same.png" alt="緑"/></body></html>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/Text/c.xhtml"###, r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>第二章</title></head><body><h1 id="c2">第二章　夜</h1><p>夜の一段目。</p><img src="../Images/shared.png" alt="共通の絵"/><img src="../Images/B/same.png" alt="青"/><p>夜の二段目。</p></body></html>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/Text/after.xhtml"###, r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>あとがき</title></head><body><h1 id="after">あとがき</h1><p>ここで終わる。</p></body></html>"###.as_bytes().to_vec()));
        }
        3 => {
            entries.push((r###"OEBPS/package.opf"###, r###"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:00000000-0000-0000-0000-000000000016</dc:identifier><dc:title>読書オラクル</dc:title><dc:language>ja</dc:language><meta property="dcterms:modified">2026-11-21T00:00:00Z</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="book" href="Text/book.xhtml" media-type="application/xhtml+xml"/><item id="shared" href="Images/shared.png" media-type="image/png"/><item id="same-a" href="Images/A/same.png" media-type="image/png"/><item id="same-b" href="Images/B/same.png" media-type="image/png"/><item id="unused" href="Images/unassigned.png" media-type="image/png"/></manifest><spine><itemref idref="book"/></spine></package>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/nav.xhtml"###, r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>目次</title></head><body><nav epub:type="toc"><h1>目次</h1><ol><li><a href="Text/book.xhtml#intro">序章</a></li><li><a href="Text/book.xhtml#c1">第一章　朝</a></li><li><a href="Text/book.xhtml#c2">第二章　夜</a></li><li><a href="Text/book.xhtml#after">あとがき</a></li></ol></nav></body></html>"###.as_bytes().to_vec()));
            entries.push((r###"OEBPS/Text/book.xhtml"###, r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>二つの章</title></head><body><section epub:type="prologue"><h1 id="intro">序章</h1><p>朝が来る前。</p></section><section epub:type="chapter"><h1 id="c1">第一章　朝</h1><p>朝の一段目。</p><img src="../Images/shared.png" alt="共通の絵"/><p>朝の二段目。</p><img src="../Images/A/same.png" alt="緑"/></section><section epub:type="chapter"><h1 id="c2">第二章　夜</h1><p>夜の一段目。</p><img src="../Images/shared.png" alt="共通の絵"/><img src="../Images/B/same.png" alt="青"/><p>夜の二段目。</p></section><section epub:type="afterword"><h1 id="after">あとがき</h1><p>ここで終わる。</p></section></body></html>"###.as_bytes().to_vec()));
        }
        _ => panic!("fixture supports only EPUB 2 and 3"),
    }
    if missing && version == 3 {
        entries.iter_mut().find(|(name,_)| *name == "OEBPS/nav.xhtml").unwrap().1 = r###"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="ja"><head><title>目次</title></head><body><nav epub:type="toc"><ol><li><a href="Text/book.xhtml#missing">存在しない位置</a></li></ol></nav></body></html>"###.as_bytes().to_vec();
    }
    if conflict && version == 2 {
        entries.iter_mut().find(|(name,_)| *name == "OEBPS/toc.ncx").unwrap().1 = r###"<?xml version="1.0"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><head><meta name="dtb:uid" content="urn:uuid:00000000-0000-0000-0000-000000000016"/></head><docTitle><text>読書オラクル</text></docTitle><navMap><navPoint id="n0" playOrder="1"><navLabel><text>序章</text></navLabel><content src="Text/intro.xhtml#intro"/></navPoint><navPoint id="n1" playOrder="2"><navLabel><text>第一章　朝</text></navLabel><content src="Text/a.xhtml#c1"/></navPoint><navPoint id="n2" playOrder="3"><navLabel><text>第三章　矛盾するラベル</text></navLabel><content src="Text/c.xhtml#c2"/></navPoint><navPoint id="n3" playOrder="4"><navLabel><text>あとがき</text></navLabel><content src="Text/after.xhtml#after"/></navPoint></navMap></ncx>"###.as_bytes().to_vec();
    }
    let borrowed: Vec<_> = entries
        .iter()
        .map(|(name, data)| (*name, data.as_slice()))
        .collect();
    zip_fixture::stored_zip(&borrowed)
}
