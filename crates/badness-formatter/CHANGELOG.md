# Changelog

## [0.17.0](https://github.com/jolars/badness/compare/badness-formatter-v0.16.0...badness-formatter-v0.17.0) (2027-01-02)

### Features

- **formatter:** recognize CJK sentence endings without whitespace ([`e10e775`](https://github.com/jolars/badness/commit/e10e7753dd67a3755b506ee7cf01d75374905878)), closes [#334](https://github.com/jolars/badness/issues/334)

### Bug Fixes

- **formatter:** preserve TeX token arguments in math ([`72a672e`](https://github.com/jolars/badness/commit/72a672e6b37df7e74aa832ecdfd3eeb27ffe1183)), fixes [#351](https://github.com/jolars/badness/issues/351)
- **formatter:** apply math spacing inside physics delimiters ([`2244605`](https://github.com/jolars/badness/commit/2244605ae588f257b8f59334bdd85d2cf365a791)), fixes [#327](https://github.com/jolars/badness/issues/327)
- **parser:** treat `lilypond` environment bodies as verbatim ([`3679c51`](https://github.com/jolars/badness/commit/3679c51d707dce1ce4ec2682900a33f4cbf4d882)), fixes [#331](https://github.com/jolars/badness/issues/331)
- **parser:** ignore inactive source after LaTeX input ends ([`0141861`](https://github.com/jolars/badness/commit/0141861ff1dbe37b12c4d3e6f016c6b5ae925d61)), fixes [#330](https://github.com/jolars/badness/issues/330)
- **formatter:** skip row terminator padding in non-alignment envs ([`8e230c0`](https://github.com/jolars/badness/commit/8e230c0efdd062fdfc75988fca2700ddcf242f0c)), fixes [#318](https://github.com/jolars/badness/issues/318)
- **formatter:** indent TikZ paths after commented options ([`a0f48b1`](https://github.com/jolars/badness/commit/a0f48b120efa2c70e0298ea472a154bbfc5f3f43)), fixes [#312](https://github.com/jolars/badness/issues/312) and [#278](https://github.com/jolars/badness/issues/278)
- **formatter:** indent TikZ conditionals in style code values ([`90f2bfb`](https://github.com/jolars/badness/commit/90f2bfb7bc9bf10d171a95faf0004db778b7bbb9)), refs [#312](https://github.com/jolars/badness/issues/312), fixes [#276](https://github.com/jolars/badness/issues/276)
- **formatter:** indent TikZ conditionals with empty branches ([`b4e03ac`](https://github.com/jolars/badness/commit/b4e03ac25da9d79d12907138e9d7b1fbd431b19f)), refs [#312](https://github.com/jolars/badness/issues/312)

### Dependencies

- updated crates/badness-parser to v0.16.1

## [0.16.0](https://github.com/jolars/badness/compare/badness-formatter-v0.15.0...badness-formatter-v0.16.0) (2026-12-14)

### Breaking changes

- **parser:** define the supported embedding API ([`623e6d5`](https://github.com/jolars/badness/commit/623e6d53639222c3ca2ec4db69b3cbfa3353312a))
- **engine:** allow new configuration fields and error variants ([`eab793e`](https://github.com/jolars/badness/commit/eab793e318b62a7e60ad461560c0fd8ff04ff70e))
- **format:** add sentence-wrap and semantic-wrap ([`d835a76`](https://github.com/jolars/badness/commit/d835a7637c49a3adb2540961835c9bec2901e633))

### Features

- **formatter:** skip configured LaTeX environments ([`3537d5f`](https://github.com/jolars/badness/commit/3537d5f75903f827451f77aadc3c2f0694708f53)), fixes [#303](https://github.com/jolars/badness/issues/303)
- **engine:** allow new configuration fields and error variants ([`eab793e`](https://github.com/jolars/badness/commit/eab793e318b62a7e60ad461560c0fd8ff04ff70e))
- **engine:** add default-based embedding options ([`4b0fef2`](https://github.com/jolars/badness/commit/4b0fef27d32e88cac34281fc9393950d1942885f))
- **lsp:** add a bibliography sorting action ([`3215418`](https://github.com/jolars/badness/commit/3215418c38375cc0fad374f870549b3fe40f9417)), refs [#294](https://github.com/jolars/badness/issues/294)
- **format:** return the replacement for a range selection ([`60e1141`](https://github.com/jolars/badness/commit/60e1141ee93e9cbbd41c571bce7aaafc1f79f1c2))
- **format:** add wrapping policies by domain ([`544912b`](https://github.com/jolars/badness/commit/544912b9db7de16ffcb87b3aec4ebf4423c3532a))
- **format:** add sentence-wrap and semantic-wrap ([`d835a76`](https://github.com/jolars/badness/commit/d835a7637c49a3adb2540961835c9bec2901e633))

### Bug Fixes

- **formatter:** honor explicit `\linebreak` in prose ([`e9e0c8f`](https://github.com/jolars/badness/commit/e9e0c8fc4aec620c1afb7abf7805666a10b64993)), fixes [#308](https://github.com/jolars/badness/issues/308)
- **formatter:** indent operand-free TeX conditionals ([`0b6b77c`](https://github.com/jolars/badness/commit/0b6b77c3795dcc99710d42f9bf9dde5562bc7158)), fixes [#286](https://github.com/jolars/badness/issues/286)
- **formatter:** preserve bibliography entry order ([`923a46b`](https://github.com/jolars/badness/commit/923a46bcd43f00a2d5f298be3b3d54129c154325)), fixes [#294](https://github.com/jolars/badness/issues/294)
- **formatter:** lay out braced TikZ loops as one construct ([`6db49a6`](https://github.com/jolars/badness/commit/6db49a63a10dcd2866f711f261e3999bea196767)), refs [#279](https://github.com/jolars/badness/issues/279)
- **formatter:** keep relations tight after opening delimiters ([`25fc15b`](https://github.com/jolars/badness/commit/25fc15b025a32b092e8a83a2d0664ae49aab4206)), fixes [#282](https://github.com/jolars/badness/issues/282)
- **formatter:** align commented TikZ paths after macros ([`17caed1`](https://github.com/jolars/badness/commit/17caed1b375bb2c8c8bb477c7bbec5dc62574586)), fixes [#281](https://github.com/jolars/badness/issues/281)
- **formatter:** keep multi-word keys intact in PGF styles ([`ac639dc`](https://github.com/jolars/badness/commit/ac639dc2be65cf159432438a9b77e1282a745206)), fixes [#280](https://github.com/jolars/badness/issues/280)
- **formatter:** keep fitting TikZ group openers on the header line ([`f497fe9`](https://github.com/jolars/badness/commit/f497fe921ff6d9168929aa56f1b3b2355e5e1723)), fixes [#279](https://github.com/jolars/badness/issues/279)
- **formatter:** indent wrapped TikZ paths in braced bodies ([`7047fb2`](https://github.com/jolars/badness/commit/7047fb2675df0f49f8636d2df84e2909190dbbeb)), fixes [#278](https://github.com/jolars/badness/issues/278)
- **formatter:** keep TikZ pic names on one line ([`c5bfa9a`](https://github.com/jolars/badness/commit/c5bfa9a072b76d49a6f3e9cc9b2b8b1d000ac565)), fixes [#277](https://github.com/jolars/badness/issues/277)
- **formatter:** align TikZ conditional branches ([`d341bf4`](https://github.com/jolars/badness/commit/d341bf4e05d8498d17e0e99a0595c3cd11f63734)), fixes [#276](https://github.com/jolars/badness/issues/276)
- **formatter:** keep multi-word keys intact around comments ([`111662a`](https://github.com/jolars/badness/commit/111662afd0179275e2d5176f21ac747b3ad7c335)), fixes [#275](https://github.com/jolars/badness/issues/275)
- **formatter:** separate TikZ setters and braced loops ([`0121a37`](https://github.com/jolars/badness/commit/0121a374aff6a531454f4fe051dff9361dbdeee4)), fixes [#274](https://github.com/jolars/badness/issues/274)
- **formatter:** use TikZ statement layout in `circuitikz` ([`c73e98c`](https://github.com/jolars/badness/commit/c73e98cf5e82cde2828c0b87fd49552892068708)), fixes [#273](https://github.com/jolars/badness/issues/273)
- **parser:** keep empty math inside bracket options ([`8f0d2e1`](https://github.com/jolars/badness/commit/8f0d2e1fff51fa6dd06ef1711b8adb2593d6efdb)), fixes [#272](https://github.com/jolars/badness/issues/272)

### Performance Improvements

- **formatter:** streamline math atom lowering ([`834b12b`](https://github.com/jolars/badness/commit/834b12bdeab927435002f9ec751f7e4580c50345))
- **formatter:** avoid redundant document scans ([`4199075`](https://github.com/jolars/badness/commit/4199075d1c5d5e749bf597e57ca49b5dedd54e3d))

### Dependencies

- updated crates/badness-parser to v0.16.0

## [0.15.0](https://github.com/jolars/badness/compare/badness-formatter-v0.14.0...badness-formatter-v0.15.0) (2026-12-03)

### Features

- **formatter:** indent `algorithmic` pseudocode blocks ([`2044a50`](https://github.com/jolars/badness/commit/2044a5084833323e2b9c71acc65df3c873a9d5a2)), fixes [#258](https://github.com/jolars/badness/issues/258)

### Bug Fixes

- **lsp:** scope range formatting to selected document blocks ([`88d2ee9`](https://github.com/jolars/badness/commit/88d2ee9bddd03ea692e2dfde51cf08ccb4d82762)), fixes [#269](https://github.com/jolars/badness/issues/269)
- **formatter:** preserve spaces at inline prose boundaries ([`f129139`](https://github.com/jolars/badness/commit/f129139c6c1aacfea583cc36c31b46927f1c1c40)), fixes [#268](https://github.com/jolars/badness/issues/268)
- **formatter:** support `tasks` environments ([`bc0eebf`](https://github.com/jolars/badness/commit/bc0eebf53e53529a9760712b7575ef018d7c1f39)), fixes [#259](https://github.com/jolars/badness/issues/259)
- **formatter:** keep TikZ statements separate ([`7fc04aa`](https://github.com/jolars/badness/commit/7fc04aa5526e7c3ca96feebf0e0eeded483a6824)), fixes [#257](https://github.com/jolars/badness/issues/257)
- **formatter:** keep TikZ coordinates together ([`e82ce95`](https://github.com/jolars/badness/commit/e82ce95cd5edd39c2f2c9e154ca02dfbc8662ad4)), fixes [#256](https://github.com/jolars/badness/issues/256)
- **formatter:** keep multi-word keyval keys together ([`bc9b2af`](https://github.com/jolars/badness/commit/bc9b2afdcb5d09d12a0a7e1f2fbfe6690b45cdd6)), fixes [#255](https://github.com/jolars/badness/issues/255)
- **formatter:** keep leading math labels separate after comments ([`831b50f`](https://github.com/jolars/badness/commit/831b50f8bf5175ae1d6ba1e6bbd11d2b1fe5d089)), fixes [#253](https://github.com/jolars/badness/issues/253)

### Dependencies

- updated crates/badness-parser to v0.15.0

## [0.14.0](https://github.com/jolars/badness/compare/badness-formatter-v0.13.0...badness-formatter-v0.14.0) (2026-11-30)

### Features

- **formatter:** align `\xymatrix` diagrams ([`4bdeb3f`](https://github.com/jolars/badness/commit/4bdeb3f5d65b38a8462c2cbd16f93614575cf19b)), fixes [#248](https://github.com/jolars/badness/issues/248)

### Bug Fixes

- restore Rust 1.89 and Markdown CI checks ([`43c374a`](https://github.com/jolars/badness/commit/43c374a8d49df82ad85a3ce11e69a3e344d0f42b))
- **parser:** recognize indented `macrocode` closers ([`5348873`](https://github.com/jolars/badness/commit/5348873436f05f5c8900ac55b3aa94beb4ea4cbb)), fixes [#250](https://github.com/jolars/badness/issues/250)
- **formatter:** keep glued delimiters on block prose arguments (#242) ([`e41eb91`](https://github.com/jolars/badness/commit/e41eb910965bcdd184c657b051b98e361058efd7)), refs [#242](https://github.com/jolars/badness/issues/242)
- **formatter:** preserve ambiguous dollar math ([`e8afbdf`](https://github.com/jolars/badness/commit/e8afbdf1ae74b211b535faf2a75a98333edda148)), fixes [#234](https://github.com/jolars/badness/issues/234)
- **formatter:** preserve TikZ calc coordinates ([`d3d8e63`](https://github.com/jolars/badness/commit/d3d8e638dec3a9bc3549742d312daeb05a83a967)), fixes [#239](https://github.com/jolars/badness/issues/239)
- **formatter:** honor `math-wrap` in `multlined` ([`c77f7d5`](https://github.com/jolars/badness/commit/c77f7d5e53b15e0e151285e5619dab4f144332e1)), fixes [#235](https://github.com/jolars/badness/issues/235)

### Performance Improvements

- **formatter:** reduce peak memory on large documents ([`7161048`](https://github.com/jolars/badness/commit/716104824bc1081104bae1f6e83200f0cc39c741)), refs [#240](https://github.com/jolars/badness/issues/240)
- **formatter:** read pending layout commands on demand ([`7a3f616`](https://github.com/jolars/badness/commit/7a3f616cfb5d81fac620e8cf68f40abb178c0c5a)), fixes [#240](https://github.com/jolars/badness/issues/240)
- **formatter:** reuse environment alignment scans ([`414f3c6`](https://github.com/jolars/badness/commit/414f3c6b0c10a8021db4adbb6b2527ef75215f33)), refs [#240](https://github.com/jolars/badness/issues/240)

### Dependencies

- updated crates/badness-parser to v0.14.0

## [0.13.0](https://github.com/jolars/badness/compare/badness-formatter-v0.12.1...badness-formatter-v0.13.0) (2026-11-20)

### Features

- **lint:** support field-level BibTeX suppression ([`53fdfef`](https://github.com/jolars/badness/commit/53fdfef72d684a67a206a4998e16b476f7c89dc6))
- **formatter:** support BibTeX format suppression ([`d5b8f61`](https://github.com/jolars/badness/commit/d5b8f61a7eca0f83e6600b59f04536d46fde4cca))

### Bug Fixes

- **formatter:** stabilize alignment fallback reflow ([`3935bb2`](https://github.com/jolars/badness/commit/3935bb262892ca8552b6c74cf3a171ba34928f98))
- indent commented minipage header continuations ([`b2d8990`](https://github.com/jolars/badness/commit/b2d89907b304a52b8dfa7203614c21a0f15dcae3))

### Dependencies

- updated crates/badness-parser to v0.13.0

## [0.12.1](https://github.com/jolars/badness/compare/badness-formatter-v0.12.0...badness-formatter-v0.12.1) (2026-11-08)

### Bug Fixes

- **formatter:** separate trailing `tikzcd` arrows ([`d27cd4a`](https://github.com/jolars/badness/commit/d27cd4a6c16e007e41d89f434c4327ad1ed91467)), fixes [#223](https://github.com/jolars/badness/issues/223)
- **formatter:** keep label and reference keys unbroken ([`2d39d5b`](https://github.com/jolars/badness/commit/2d39d5b7d1ea11fc9dba070a9401535acf28d745)), fixes [#222](https://github.com/jolars/badness/issues/222)

### Dependencies

- updated crates/badness-parser to v0.12.1

## [0.12.0](https://github.com/jolars/badness/compare/badness-formatter-v0.11.0...badness-formatter-v0.12.0) (2026-11-02)

### Features

- **formatter:** normalize package and option spacing ([`950255b`](https://github.com/jolars/badness/commit/950255b6ad0be3f4a5abe8780fa4ab89716ae96f)), closes [#213](https://github.com/jolars/badness/issues/213)

### Bug Fixes

- exclude table captions from column widths ([`1c93df1`](https://github.com/jolars/badness/commit/1c93df1ab874bb35feb395f084ded518b2d0285c)), fixes [#215](https://github.com/jolars/badness/issues/215)

### Dependencies

- updated crates/badness-parser to v0.12.0

## [0.11.0](https://github.com/jolars/badness/compare/badness-formatter-v0.10.2...badness-formatter-v0.11.0) (2026-10-18)

### Features

- harmonize field order ([`c28c173`](https://github.com/jolars/badness/commit/c28c1731cd7ff8ac209340c0efa6721db02e92f7))

### Bug Fixes

- **formatter:** space sized math delimiters ([`4673f2f`](https://github.com/jolars/badness/commit/4673f2fc2e4ea1d226b8d484ff76289fcb634dae)), fixes [#211](https://github.com/jolars/badness/issues/211)
- preserve inline list suffix spacing ([`fef9350`](https://github.com/jolars/badness/commit/fef93506ed23405eb361185115850354e13b8405)), fixes [#209](https://github.com/jolars/badness/issues/209)
- format inline list items on separate lines ([`271edc0`](https://github.com/jolars/badness/commit/271edc08759ba7cfb6d1d9111b881350798e7a82)), fixes [#210](https://github.com/jolars/badness/issues/210)

### Dependencies

- updated crates/badness-parser to v0.11.2

## [0.10.2](https://github.com/jolars/badness/compare/badness-formatter-v0.10.1...badness-formatter-v0.10.2) (2026-10-08)

### Bug Fixes

- **formatter:** separate multiline math siblings ([`d8d4531`](https://github.com/jolars/badness/commit/d8d4531175eb718474be51dfbe5a8bcc8fee676b)), fixes [#204](https://github.com/jolars/badness/issues/204)
- **formatter:** put intertext on separate lines ([`7da63df`](https://github.com/jolars/badness/commit/7da63df45871ee29e2d7bde04d1c595f9fccaa8c)), fixes [#202](https://github.com/jolars/badness/issues/202)
- **formatter:** split leading labels in math grids ([`561dff9`](https://github.com/jolars/badness/commit/561dff953e06e0eb8e9ea5659b492adff11b3652)), fixes [#201](https://github.com/jolars/badness/issues/201)
- **formatter:** format CAS affiliations as keyvals ([`9b550a9`](https://github.com/jolars/badness/commit/9b550a966fe89fae8d798c2f2446fca9ad4dc4d0))

### Dependencies

- updated crates/badness-parser to v0.11.1

## [0.10.1](https://github.com/jolars/badness/compare/badness-formatter-v0.10.0...badness-formatter-v0.10.1) (2026-10-06)

### Bug Fixes

- **formatter:** preserve Beamer overlay body lines ([`1576e17`](https://github.com/jolars/badness/commit/1576e1741bda11543cacd90fa16607c310fa92d6))
- **format:** normalize algorithm2e statement spacing ([`aaff9b9`](https://github.com/jolars/badness/commit/aaff9b96397c3f324231eec8e30bd7360165196c)), fixes [#193](https://github.com/jolars/badness/issues/193)

### Dependencies

- updated crates/badness-parser to v0.11.0

## [0.10.0](https://github.com/jolars/badness/compare/badness-formatter-v0.9.0...badness-formatter-v0.10.0) (2026-09-27)

### Features
- **formatter:** make relation alignment width-aware ([`9cf602e`](https://github.com/jolars/badness/commit/9cf602e266e80838822c8d6651838609092121ea))

### Bug Fixes
- **formatter:** keep environment argument values intact ([`8b50184`](https://github.com/jolars/badness/commit/8b501845e18182ecb9eee6cf68cbe04f6601a744))
- **formatter:** ignore trailing header comment width ([`21c5b49`](https://github.com/jolars/badness/commit/21c5b49baf8653dde26090de5b758fe393095d49))
- **formatter:** fill textual optional arguments ([`34b86fe`](https://github.com/jolars/badness/commit/34b86fe1df0603461950c776a8b44c0d2aeb0ea3))
- **formatter:** keep inline prose delimiters glued ([`5607cef`](https://github.com/jolars/badness/commit/5607ceff8415f199743a7ebe1b84a4faaef78425)), fixes [#188](https://github.com/jolars/badness/issues/188)

## [0.9.0](https://github.com/jolars/badness/compare/badness-formatter-v0.8.3...badness-formatter-v0.9.0) (2026-09-21)

### Features
- **format:** honor width in semantic wrapping ([`fc6feee`](https://github.com/jolars/badness/commit/fc6feee476e9c88a4f3acb90e43ae3b2a96840ac)), closes [#183](https://github.com/jolars/badness/issues/183)

### Bug Fixes
- **parser:** capture xparse `c` environment bodies ([`a3558a5`](https://github.com/jolars/badness/commit/a3558a5c054821ee48b2ee1a7e38b0e1f81c146c)), fixes [#184](https://github.com/jolars/badness/issues/184)
- **formatter:** preserve glued opaque environments ([`cab55f6`](https://github.com/jolars/badness/commit/cab55f6e8d396afc803fe7b80702bce47b46e272))

### Dependencies
- updated crates/badness-parser to v0.10.0

## [0.8.3](https://github.com/jolars/badness/compare/badness-formatter-v0.8.2...badness-formatter-v0.8.3) (2026-09-03)

### Bug Fixes
- **formatter:** stabilize long optionals ([`04d8ecf`](https://github.com/jolars/badness/commit/04d8ecfc280b9071b759724dcfa7347b75b20219))
- **formatter:** format empheq as math ([`e7a2140`](https://github.com/jolars/badness/commit/e7a21409a0164e27003b95521fcf19add3d719ee)), fixes [#172](https://github.com/jolars/badness/issues/172)
- **formatter:** explode column specs ([`583a98d`](https://github.com/jolars/badness/commit/583a98dd6ac96b6b1159132580c4eb33da80c345))

### Dependencies
- updated crates/badness-parser to v0.9.0

## [0.8.2](https://github.com/jolars/badness/compare/badness-formatter-v0.8.1...badness-formatter-v0.8.2) (2026-08-31)

### Bug Fixes
- **formatter:** keep dtx labels with headings ([`04d2073`](https://github.com/jolars/badness/commit/04d20736e8515e6cf17249e821eb8875cc64a548)), fixes [#166](https://github.com/jolars/badness/issues/166)
- **formatter:** attach citations to sentences ([`57e9bb8`](https://github.com/jolars/badness/commit/57e9bb8c25ff4315de9f4d978c930c7b41c21c15)), fixes [#163](https://github.com/jolars/badness/issues/163)
- **formatter:** indent environment header arguments ([`1431943`](https://github.com/jolars/badness/commit/14319433e12932a40fba8eb93b1813cd9de2ff97))
- **formatter:** normalize commented env args ([`6154eb9`](https://github.com/jolars/badness/commit/6154eb9a0bbf7e8d961ca66bc7863b9e1779654f))

### Dependencies
- updated crates/badness-parser to v0.8.1

## [0.8.1](https://github.com/jolars/badness/compare/badness-formatter-v0.8.0...badness-formatter-v0.8.1) (2026-08-28)

### Bug Fixes
- **formatter:** drop root block indentation ([`aad72e8`](https://github.com/jolars/badness/commit/aad72e87c593241beef4169ea9e06fc543815df1)), fixes [#162](https://github.com/jolars/badness/issues/162)
- **formatter:** align macro statement prefixes ([`4e7efa5`](https://github.com/jolars/badness/commit/4e7efa558386c94be8ba5da640b01a1d8dd35866)), fixes [#158](https://github.com/jolars/badness/issues/158)
- **formatter:** prioritize math breakpoints ([`9f85294`](https://github.com/jolars/badness/commit/9f852940dc914f6a589c1dd484cc78ba3fe0f47c))
- **formatter:** preserve postfix limit signs ([`658ef51`](https://github.com/jolars/badness/commit/658ef51b417d6af26e78d0ec839b050186998bfc))

### Dependencies
- updated crates/badness-parser to v0.8.0

## [0.8.0](https://github.com/jolars/badness/compare/badness-formatter-v0.7.0...badness-formatter-v0.8.0) (2026-08-27)

### Features
- **formatter:** close display math lines ([`7394f25`](https://github.com/jolars/badness/commit/7394f2547d34c22f1d005c7832273200ddae4d80))
- **formatter:** glue inline command arguments ([`f1093ff`](https://github.com/jolars/badness/commit/f1093ff47df04a3921f3608408e8f4b74de14a2d))
- **formatter:** split environment keyvals ([`3ea1412`](https://github.com/jolars/badness/commit/3ea14126ad154a33deab073d1142524370a29174))

### Bug Fixes
- **formatter:** preserve BibTeX lint directives ([`e0567a9`](https://github.com/jolars/badness/commit/e0567a9b2034a68737d0cb5b54f25a1c581bf8cc)), fixes [#159](https://github.com/jolars/badness/issues/159)
- **formatter:** align commented statements ([`440eca0`](https://github.com/jolars/badness/commit/440eca0d1f8f9ebe955e70a0e3d56e9be99b9b01)), fixes [#158](https://github.com/jolars/badness/issues/158)
- **formatter:** split commented begin tails ([`5d30318`](https://github.com/jolars/badness/commit/5d303186c912fb778ac09c7bbf56c612f50d508f))
- **formatter:** tighten keyval commas ([`d9a3453`](https://github.com/jolars/badness/commit/d9a3453f54dfaa3e8ef943a6ea8a7b25d469bec5))
- **formatter:** preserve authored line-break rows ([`4886414`](https://github.com/jolars/badness/commit/488641446488f0b9360e16890cec8ab5367c606f))
- **formatter:** keep labels with headings ([`7ba5fa5`](https://github.com/jolars/badness/commit/7ba5fa57be034a78598c248dbfa630b8c3852046))
- **formatter:** match omitted environment slots ([`c00340f`](https://github.com/jolars/badness/commit/c00340f45f3b0c55bf48becc2365e77cf2ea464f))
- **formatter:** honor control-word boundaries ([`4ee6fc6`](https://github.com/jolars/badness/commit/4ee6fc6d89bf1314f8a319fd8805835fd37a92c5))
- **formatter:** recognize unary math signs ([`6afa14f`](https://github.com/jolars/badness/commit/6afa14fa237327e9de92fbc0cbf1be3e4d8c6acc))

### Performance Improvements
- **formatter:** cache group break state ([`4a37963`](https://github.com/jolars/badness/commit/4a37963a7fefc8027997757ab4d7d24d150bf509))

### Dependencies
- updated crates/badness-parser to v0.7.0

## [0.7.0](https://github.com/jolars/badness/compare/badness-formatter-v0.6.0...badness-formatter-v0.7.0) (2026-08-26)

### Features
- **formatter:** configure item indentation ([`b869f10`](https://github.com/jolars/badness/commit/b869f10f482a53b0da061db8cf433c818f526889)), closes [#150](https://github.com/jolars/badness/issues/150)
- **formatter:** indent commented begin arguments ([`1da8350`](https://github.com/jolars/badness/commit/1da83509b392e0ca6df7ddf3a1f33c52851ba0f8))

### Bug Fixes
- **formatter:** close environment lines ([`c72d71d`](https://github.com/jolars/badness/commit/c72d71d5169f6681388c36fc944f8f306f930891))
- **formatter:** treat gathered as math ([`b31668c`](https://github.com/jolars/badness/commit/b31668c5cd9ce580ccc5d03514c94db62569fcb9))
- **formatter:** preserve math tail context ([`6dcb8ed`](https://github.com/jolars/badness/commit/6dcb8ed58b12f9ce85cedd686614dcc58b348229))
- **formatter:** align nested math environments ([`eeebbbf`](https://github.com/jolars/badness/commit/eeebbbf640c3d8c78dbfb4e0cd2c422fd7be6855))
- support Rust 1.94 ([`a7afd67`](https://github.com/jolars/badness/commit/a7afd671f94f11b0fda1931dc9eef7ba98b67679))

### Dependencies
- updated crates/badness-parser to v0.6.0

## [0.6.0](https://github.com/jolars/badness/compare/badness-formatter-v0.5.0...badness-formatter-v0.6.0) (2026-08-25)

### Features
- **formatter:** separate section headings ([`a75a46e`](https://github.com/jolars/badness/commit/a75a46efb9e5affa891f0ca433a44409507b5abf))
- **formatter:** align row terminators ([`7277610`](https://github.com/jolars/badness/commit/7277610c009de809144ae5fdfbd8b542a1e4823b))
- **lint:** detect extra alignment tabs ([`1129686`](https://github.com/jolars/badness/commit/11296869acb904d5d00457e74421122bd503feb6))

### Bug Fixes
- **formatter:** keep scripted colon relations tight ([`77833dc`](https://github.com/jolars/badness/commit/77833dc6b80ec1e4c9f4c209d735388145ff7a90))
- **formatter:** preserve colon relations ([`dbb64a2`](https://github.com/jolars/badness/commit/dbb64a29d381ce16f9ede755cdbb9b3c6a2d8af1))
- **lsp:** scope range formatting to selection ([`4439eeb`](https://github.com/jolars/badness/commit/4439eeb417c72403f8df081256ba20988c81b459)), fixes [#149](https://github.com/jolars/badness/issues/149)
- **formatter:** wrap long citation lists ([`8dbca9e`](https://github.com/jolars/badness/commit/8dbca9e4800b816424eee26c71fa747d475b3c67))

### Dependencies
- updated crates/badness-parser to v0.5.0

## [0.5.0](https://github.com/jolars/badness/compare/badness-formatter-v0.4.0...badness-formatter-v0.5.0) (2026-08-24)

### Features
- **formatter:** glue item overlays ([`e7b3efe`](https://github.com/jolars/badness/commit/e7b3efe42595e9c8f060b4700c79579981d90fc5))
- **formatter:** unify math spacing ([`170da11`](https://github.com/jolars/badness/commit/170da11a42e15a730e8d5606ea2f4e7f87297185))
- add semantic math atom classification ([`3889311`](https://github.com/jolars/badness/commit/388931180fec563d358aef9d2d20f8d6993ddaf1))
- **parser:** add argument domains ([`f7f4b01`](https://github.com/jolars/badness/commit/f7f4b011661f0106028c5e75896096b9b310f4d4))

### Bug Fixes
- **parser:** consume CRLF control symbols atomically ([`20dd182`](https://github.com/jolars/badness/commit/20dd18273e2aec5862abbb5d2d2f945b74467968))
- **formatter:** stabilize slash spacing ([`8f2e7ce`](https://github.com/jolars/badness/commit/8f2e7cee1140eb2e39a24211c963a70d50a34172)), fixes [#143](https://github.com/jolars/badness/issues/143)
- **formatter:** preserve trailing control newline ([`2a7977b`](https://github.com/jolars/badness/commit/2a7977b9083a3ff653c87c95768509cec27321f6)), fixes [#141](https://github.com/jolars/badness/issues/141)
- **parser:** parse href URLs verbatim ([`03ad84f`](https://github.com/jolars/badness/commit/03ad84f6d78307d155a543b52047e6fc33591d51))
- **formatter:** preserve glued forced blocks ([`4938f6c`](https://github.com/jolars/badness/commit/4938f6c1a93cedf8ca6a5bfac592b839d5a28226))
- **formatter:** align virtual dtx tables ([`e0a2cde`](https://github.com/jolars/badness/commit/e0a2cde90da208f5f7b8cad42987ee0ec8bd8099))
- **formatter:** bound relation alignment ([`a560698`](https://github.com/jolars/badness/commit/a5606989918276da0d9579e7df9abddf2d4180e7))
- **formatter:** preserve math line breaks ([`a1ad967`](https://github.com/jolars/badness/commit/a1ad9676f609c6664371e18365833280cda20018))

### Dependencies
- updated crates/badness-parser to v0.4.0

## [0.4.0](https://github.com/jolars/badness/compare/badness-formatter-v0.3.0...badness-formatter-v0.4.0) (2026-08-20)

### Breaking changes
- **parser:** arity-directed expl3 attachment (#119) ([`5f2f9d8`](https://github.com/jolars/badness/commit/5f2f9d8d7d1abd93b054616e34ed07aa121da662))

### Features
- **formatter:** format DTX doc environments ([`ac98c95`](https://github.com/jolars/badness/commit/ac98c9564f4e7a4082cc7fe2be0fa3a3c3e678a3)), fixes [#127](https://github.com/jolars/badness/issues/127)
- **parser:** arity-directed expl3 attachment (#119) ([`5f2f9d8`](https://github.com/jolars/badness/commit/5f2f9d8d7d1abd93b054616e34ed07aa121da662))
- **formatter:** wrap picture statements at TikZ unit boundaries ([`5079f96`](https://github.com/jolars/badness/commit/5079f9607c5c8fcc9d021ba5b270347f7c6af524))
- **formatter:** hang statement continuations in picture bodies ([`5266aba`](https://github.com/jolars/badness/commit/5266aba65c4f0caa2cf5deebe8925ef70c9b9689))
- **parser:** wrap picture-body statements in STATEMENT nodes ([`abb16f4`](https://github.com/jolars/badness/commit/abb16f4948aea7e275cdba622ab4571701cd7682))

### Bug Fixes
- **formatter:** preserve verbatim arguments ([`7d39e61`](https://github.com/jolars/badness/commit/7d39e61cd3854c41c43ef7c4cee938c968259a2b)), fixes [#134](https://github.com/jolars/badness/issues/134)
- **formatter:** preserve TeX line semantics ([`f16188b`](https://github.com/jolars/badness/commit/f16188b5adb7b0132a58dbc05fcd435456843c3b)), fixes [#132](https://github.com/jolars/badness/issues/132)
- **formatter:** handle mixed dtx doc regions ([`6edfd81`](https://github.com/jolars/badness/commit/6edfd81f713baa6118838e23d79edbce0653fa76)), fixes [#126](https://github.com/jolars/badness/issues/126)
- preserve dtx documentation math ([`de0c54c`](https://github.com/jolars/badness/commit/de0c54cbedb2ae7cea6ab55204278fdd5bf2a49f)), fixes [#138](https://github.com/jolars/badness/issues/138)
- **formatter:** preserve DTX margin semantics ([`5dc60ec`](https://github.com/jolars/badness/commit/5dc60ecf24ab42152a2ae052c9f4fd615a966c5f)), fixes [#125](https://github.com/jolars/badness/issues/125)
- **formatter:** stabilize DTX prose atoms ([`35164ab`](https://github.com/jolars/badness/commit/35164ab7e008df1ead9c54886d4cf3bc74e35fbf)), fixes [#128](https://github.com/jolars/badness/issues/128)
- **formatter:** preserve guarded dtx paragraphs ([`0373420`](https://github.com/jolars/badness/commit/03734200431df441c48c706444633df287e26542)), fixes [#123](https://github.com/jolars/badness/issues/123)
- **formatter:** preserve guarded dtx commands ([`3d5d7ea`](https://github.com/jolars/badness/commit/3d5d7eaf2eac254bcff86b91bfe6103e36b548fd)), ref [#122](https://github.com/jolars/badness/issues/122)
- fix formatter keyval separator idempotency ([`3d6ffa7`](https://github.com/jolars/badness/commit/3d6ffa7398053783709456c6f467ca3ec2873a81)), closes [#121](https://github.com/jolars/badness/issues/121)
- **formatter:** retain math environment begin tails ([`2af7cb1`](https://github.com/jolars/badness/commit/2af7cb1aa5b1f6524a7274ed5eacdbac89197e94))

### Dependencies
- updated crates/badness-parser to v0.3.0

## [0.3.0](https://github.com/jolars/badness/compare/badness-formatter-v0.2.0...badness-formatter-v0.3.0) (2026-08-14)

### Features
- **config:** declare environments in `badness.toml` (#115) ([`a80b5af`](https://github.com/jolars/badness/commit/a80b5af3a42d8587cd323eb7f3e7bbdb4e20da5b))
- **formatter:** lay out picture bodies as statements ([`b437091`](https://github.com/jolars/badness/commit/b4370913f7bda378a41ca5b10c4ab01eb1cee35c)), closes [#114](https://github.com/jolars/badness/issues/114)
- **linter:** add `% badness-lint` suppression directives ([`c03114d`](https://github.com/jolars/badness/commit/c03114d711e15157c22d7fc98c928e13da5f1285)), refs [#114](https://github.com/jolars/badness/issues/114)
- **formatter:** add suppression comment directives ([`1810cde`](https://github.com/jolars/badness/commit/1810cdedaf0e8290a0ab04e28ba0f4360f4f282e)), refs [#114](https://github.com/jolars/badness/issues/114)
- **formatter:** segment a mandatory keyval group ([`d79ec73`](https://github.com/jolars/badness/commit/d79ec73a7cef2317880cd33b2eac98725cd05f8a))
- **formatter:** width-driven layout for opaque brace groups ([`03022a8`](https://github.com/jolars/badness/commit/03022a87fd312e08411c71e3ed6e65e5e30ec669))
- **cli:** add the strict trivia-invariance check ([`3796d7a`](https://github.com/jolars/badness/commit/3796d7a876a464ffa1f7284678b73e6683bde732))
- **parser:** pair user-defined environment delimiters ([`2bbff60`](https://github.com/jolars/badness/commit/2bbff600db873eb5c61008972924b318b7f01d4e)), closes [#109](https://github.com/jolars/badness/issues/109)
- **formatter:** lay conditionals out all-or-nothing ([`ed84bfe`](https://github.com/jolars/badness/commit/ed84bfef3441f467d40737bd12255dfcefbd6b71))
- **bib:** parse and preserve `%` comments ([`e005cc9`](https://github.com/jolars/badness/commit/e005cc96242ca01d886e18c2e32ccd027f8471c3))
- **formatter:** explode sibling-attached expl3 branches ([`d3fc51a`](https://github.com/jolars/badness/commit/d3fc51a9c5f7e8274e3cca8db885be1cc4831d77))
- **formatter:** expand optional arguments to the width ([`4c28ba4`](https://github.com/jolars/badness/commit/4c28ba4898ee417516acbc168b62388c3e3ba6d5))
- **formatter:** add optional serde and schema features ([`80726c7`](https://github.com/jolars/badness/commit/80726c75438afedf4f4d272ddae41707c178c364))
- **formatter:** reflow doc-margined out-of-region expl3 runs ([`aa9445a`](https://github.com/jolars/badness/commit/aa9445a015b47f3cee85980ca7aa259e05b29562))
- **formatter:** reflow dtx prose around margined blocks ([`4f118a2`](https://github.com/jolars/badness/commit/4f118a2a946cc2a6ef44afd4129f082aa2c68c34))

### Bug Fixes
- **formatter:** break a keyval group's glued opener ([`507a982`](https://github.com/jolars/badness/commit/507a982856b1c1b706328b04490cdc63cc3dfb32))
- **formatter:** body a `\begin` tail past the declared arity ([`bd7028e`](https://github.com/jolars/badness/commit/bd7028e3d229b89eb7f38b958b0840c0b7b48448))
- **formatter:** guard a prose argument's edge comments ([`8976815`](https://github.com/jolars/badness/commit/8976815e40136b5c1bcc31e2dac9f20096f27075))
- **formatter:** make optional fallbacks deterministic ([`9d2095c`](https://github.com/jolars/badness/commit/9d2095c18b24d4f1e5a1c0cb17979218f6e564d6))
- **formatter:** break around curated block-level commands ([`09b8d4f`](https://github.com/jolars/badness/commit/09b8d4f182f48a07fb77dd770e31f2b0835e213f))
- **parser:** harden environment-alias pairing ([`84f11a2`](https://github.com/jolars/badness/commit/84f11a2a3fbc931fbe19cf87e3d9ba125e35323d))
- **formatter:** correct what `lower_conditional` assumes ([`902dbd9`](https://github.com/jolars/badness/commit/902dbd981991fdc5ce74d570e365c92d37e323b8))
- **formatter:** break around sectioning commands ([`f4be809`](https://github.com/jolars/badness/commit/f4be80984f304db5c989a48d41d7c24e7c601715))
- **formatter:** stop deleting `]` inside prose arguments ([`7d2799f`](https://github.com/jolars/badness/commit/7d2799fd988f820ed7b42e66766d9cfb53f66fae))

### Performance Improvements
- **formatter:** gate the doc-margin scans on `cx.is_dtx` ([`4e7babf`](https://github.com/jolars/badness/commit/4e7babfe3b2a828e86f6102fbbffff353e956838))

### Dependencies
- updated crates/badness-parser to v0.2.0

## [0.2.0](https://github.com/jolars/badness/compare/badness-formatter-v0.1.0...badness-formatter-v0.2.0) (2026-08-07)

### Features
- **formatter:** default every file kind to reflow ([`ba9f2f9`](https://github.com/jolars/badness/commit/ba9f2f9dde4d8f50e073f53b6fd0b643787c0539))
- **formatter:** add a line-ending style ([`373a16c`](https://github.com/jolars/badness/commit/373a16c5012b53d4d8f500e19f396e0c66728aa2))

### Bug Fixes
- **formatter:** hug detonating atoms in fallback fills ([`db63ddb`](https://github.com/jolars/badness/commit/db63ddbf49cf58bc5534106894131e9a2686bec1))
- **formatter:** accept a relation as an expl3 `N` slot ([`4a3d92b`](https://github.com/jolars/badness/commit/4a3d92b908081b34c0899f471efabe8d573e3c3e)), closes [#106](https://github.com/jolars/badness/issues/106)
- **formatter:** gate the expl3 forced-break dispatch in fallback lines ([`7437f69`](https://github.com/jolars/badness/commit/7437f692b549ef64f7450e4e63450ba09943181b))
- **formatter:** keep fitting math segments flat ([`903ec3e`](https://github.com/jolars/badness/commit/903ec3e240023ea1f68af3b8a1a78d4151b3e97d))

### Dependencies
- updated crates/badness-parser to v0.1.1
