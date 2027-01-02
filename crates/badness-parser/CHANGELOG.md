# Changelog

## [0.16.1](https://github.com/jolars/badness/compare/badness-parser-v0.16.0...badness-parser-v0.16.1) (2027-01-02)

### Bug Fixes

- **formatter:** preserve TeX token arguments in math ([`72a672e`](https://github.com/jolars/badness/commit/72a672e6b37df7e74aa832ecdfd3eeb27ffe1183)), fixes [#351](https://github.com/jolars/badness/issues/351)
- **formatter:** apply math spacing inside physics delimiters ([`2244605`](https://github.com/jolars/badness/commit/2244605ae588f257b8f59334bdd85d2cf365a791)), fixes [#327](https://github.com/jolars/badness/issues/327)
- **parser:** treat `lilypond` environment bodies as verbatim ([`3679c51`](https://github.com/jolars/badness/commit/3679c51d707dce1ce4ec2682900a33f4cbf4d882)), fixes [#331](https://github.com/jolars/badness/issues/331)
- **parser:** ignore inactive source after LaTeX input ends ([`0141861`](https://github.com/jolars/badness/commit/0141861ff1dbe37b12c4d3e6f016c6b5ae925d61)), fixes [#330](https://github.com/jolars/badness/issues/330)

## [0.16.0](https://github.com/jolars/badness/compare/badness-parser-v0.15.0...badness-parser-v0.16.0) (2026-12-14)

### Breaking changes

- **parser:** define the supported embedding API ([`623e6d5`](https://github.com/jolars/badness/commit/623e6d53639222c3ca2ec4db69b3cbfa3353312a))
- **engine:** allow new configuration fields and error variants ([`eab793e`](https://github.com/jolars/badness/commit/eab793e318b62a7e60ad461560c0fd8ff04ff70e))

### Features

- **engine:** allow new configuration fields and error variants ([`eab793e`](https://github.com/jolars/badness/commit/eab793e318b62a7e60ad461560c0fd8ff04ff70e))
- **engine:** add default-based embedding options ([`4b0fef2`](https://github.com/jolars/badness/commit/4b0fef27d32e88cac34281fc9393950d1942885f))
- **lsp:** add a bibliography sorting action ([`3215418`](https://github.com/jolars/badness/commit/3215418c38375cc0fad374f870549b3fe40f9417)), refs [#294](https://github.com/jolars/badness/issues/294)

### Bug Fixes

- **parser:** keep declarations independent of catalog growth ([`ec98ce6`](https://github.com/jolars/badness/commit/ec98ce6c80cbc9fea3b2b67c254be87ec00d827f))
- **lint:** recognize `lstinputlisting` labels ([`ab412fe`](https://github.com/jolars/badness/commit/ab412fecb8f0072a5d0630866ac8832405627b27)), fixes [#289](https://github.com/jolars/badness/issues/289)
- **formatter:** lay out braced TikZ loops as one construct ([`6db49a6`](https://github.com/jolars/badness/commit/6db49a63a10dcd2866f711f261e3999bea196767)), refs [#279](https://github.com/jolars/badness/issues/279)
- **formatter:** keep TikZ pic names on one line ([`c5bfa9a`](https://github.com/jolars/badness/commit/c5bfa9a072b76d49a6f3e9cc9b2b8b1d000ac565)), fixes [#277](https://github.com/jolars/badness/issues/277)
- **formatter:** separate TikZ setters and braced loops ([`0121a37`](https://github.com/jolars/badness/commit/0121a374aff6a531454f4fe051dff9361dbdeee4)), fixes [#274](https://github.com/jolars/badness/issues/274)
- **formatter:** use TikZ statement layout in `circuitikz` ([`c73e98c`](https://github.com/jolars/badness/commit/c73e98cf5e82cde2828c0b87fd49552892068708)), fixes [#273](https://github.com/jolars/badness/issues/273)
- **parser:** keep empty math inside bracket options ([`8f0d2e1`](https://github.com/jolars/badness/commit/8f0d2e1fff51fa6dd06ef1711b8adb2593d6efdb)), fixes [#272](https://github.com/jolars/badness/issues/272)

### Performance Improvements

- **parser:** splice spaces inside prose paragraphs ([`2fb5365`](https://github.com/jolars/badness/commit/2fb53651444b1333b89eb32cb73daac818c984c5))
- **lsp:** speed up folding range collection ([`2d9317f`](https://github.com/jolars/badness/commit/2d9317f39c5676c3dfef3a45beb2e86f5b04ac78))

## [0.15.0](https://github.com/jolars/badness/compare/badness-parser-v0.14.0...badness-parser-v0.15.0) (2026-12-03)

### Features

- **formatter:** indent `algorithmic` pseudocode blocks ([`2044a50`](https://github.com/jolars/badness/commit/2044a5084833323e2b9c71acc65df3c873a9d5a2)), fixes [#258](https://github.com/jolars/badness/issues/258)

### Bug Fixes

- recognize cleveref label and page references ([`d912da9`](https://github.com/jolars/badness/commit/d912da9efb5808e4a08c34ba2f0e1b60b8fdcd0d)), fixes [#260](https://github.com/jolars/badness/issues/260)
- **formatter:** support `tasks` environments ([`bc0eebf`](https://github.com/jolars/badness/commit/bc0eebf53e53529a9760712b7575ef018d7c1f39)), fixes [#259](https://github.com/jolars/badness/issues/259)
- **formatter:** keep TikZ statements separate ([`7fc04aa`](https://github.com/jolars/badness/commit/7fc04aa5526e7c3ca96feebf0e0eeded483a6824)), fixes [#257](https://github.com/jolars/badness/issues/257)
- **formatter:** keep TikZ coordinates together ([`e82ce95`](https://github.com/jolars/badness/commit/e82ce95cd5edd39c2f2c9e154ca02dfbc8662ad4)), fixes [#256](https://github.com/jolars/badness/issues/256)
- **linter:** resolve labels used by `\hyperref` ([`ff259b2`](https://github.com/jolars/badness/commit/ff259b29a56d08115f1b98ad0d99825f44df3070)), fixes [#252](https://github.com/jolars/badness/issues/252)

## [0.14.0](https://github.com/jolars/badness/compare/badness-parser-v0.13.0...badness-parser-v0.14.0) (2026-11-30)

### Features

- **formatter:** align `\xymatrix` diagrams ([`4bdeb3f`](https://github.com/jolars/badness/commit/4bdeb3f5d65b38a8462c2cbd16f93614575cf19b)), fixes [#248](https://github.com/jolars/badness/issues/248)

### Bug Fixes

- **parser:** recognize indented `macrocode` closers ([`5348873`](https://github.com/jolars/badness/commit/5348873436f05f5c8900ac55b3aa94beb4ea4cbb)), fixes [#250](https://github.com/jolars/badness/issues/250)
- **formatter:** honor `math-wrap` in `multlined` ([`c77f7d5`](https://github.com/jolars/badness/commit/c77f7d5e53b15e0e151285e5619dab4f144332e1)), fixes [#235](https://github.com/jolars/badness/issues/235)

### Performance Improvements

- **formatter:** reduce peak memory on large documents ([`7161048`](https://github.com/jolars/badness/commit/716104824bc1081104bae1f6e83200f0cc39c741)), refs [#240](https://github.com/jolars/badness/issues/240)

## [0.13.0](https://github.com/jolars/badness/compare/badness-parser-v0.12.1...badness-parser-v0.13.0) (2026-11-20)

### Features

- lint braced expl3 `N` arguments on opt-in ([`2a99f95`](https://github.com/jolars/badness/commit/2a99f9523890efc1de658d5b41935e8e69bb2233))
- lint expl3 deprecations and variable operations ([`b8deb3b`](https://github.com/jolars/badness/commit/b8deb3b054e97ff01282aa7084ac1ec349699d39))
- **lint:** support field-level BibTeX suppression ([`53fdfef`](https://github.com/jolars/badness/commit/53fdfef72d684a67a206a4998e16b476f7c89dc6))
- **formatter:** support BibTeX format suppression ([`d5b8f61`](https://github.com/jolars/badness/commit/d5b8f61a7eca0f83e6600b59f04536d46fde4cca))
- **lint:** add opt-in `unexplained-suppression` rule ([`b82ced7`](https://github.com/jolars/badness/commit/b82ced72d19a82f0b4b6b4975377e0aa1b45ec1e))

### Bug Fixes

- indent commented minipage header continuations ([`b2d8990`](https://github.com/jolars/badness/commit/b2d89907b304a52b8dfa7203614c21a0f15dcae3))
- **lsp:** resolve captions within their owning float ([`3bc69ea`](https://github.com/jolars/badness/commit/3bc69eac885074ed17a4f3fa1692c49884bf58ef)), fixes [#230](https://github.com/jolars/badness/issues/230)

## [0.12.1](https://github.com/jolars/badness/compare/badness-parser-v0.12.0...badness-parser-v0.12.1) (2026-11-08)

### Bug Fixes

- **formatter:** keep label and reference keys unbroken ([`2d39d5b`](https://github.com/jolars/badness/commit/2d39d5b7d1ea11fc9dba070a9401535acf28d745)), fixes [#222](https://github.com/jolars/badness/issues/222)

## [0.12.0](https://github.com/jolars/badness/compare/badness-parser-v0.11.2...badness-parser-v0.12.0) (2026-11-02)

### Features

- **formatter:** normalize package and option spacing ([`950255b`](https://github.com/jolars/badness/commit/950255b6ad0be3f4a5abe8780fa4ab89716ae96f)), closes [#213](https://github.com/jolars/badness/issues/213)

## [0.11.2](https://github.com/jolars/badness/compare/badness-parser-v0.11.1...badness-parser-v0.11.2) (2026-10-18)

### Bug Fixes

- preserve inline list suffix spacing ([`fef9350`](https://github.com/jolars/badness/commit/fef93506ed23405eb361185115850354e13b8405)), fixes [#209](https://github.com/jolars/badness/issues/209)
- format inline list items on separate lines ([`271edc0`](https://github.com/jolars/badness/commit/271edc08759ba7cfb6d1d9111b881350798e7a82)), fixes [#210](https://github.com/jolars/badness/issues/210)

## [0.11.1](https://github.com/jolars/badness/compare/badness-parser-v0.11.0...badness-parser-v0.11.1) (2026-10-08)

### Bug Fixes

- **formatter:** format CAS affiliations as keyvals ([`9b550a9`](https://github.com/jolars/badness/commit/9b550a966fe89fae8d798c2f2446fca9ad4dc4d0))

## [0.11.0](https://github.com/jolars/badness/compare/badness-parser-v0.10.0...badness-parser-v0.11.0) (2026-10-06)

### Features

- **lsp:** distinguish symbol completions ([`92ed0e4`](https://github.com/jolars/badness/commit/92ed0e486bd7700fe99edfe99725c52882ea0196)), closes [#190](https://github.com/jolars/badness/issues/190)

### Bug Fixes

- replace full reference completion keys ([`cc2ab0e`](https://github.com/jolars/badness/commit/cc2ab0e167c9d9713dfafe8fb2f7f6c23db1d8b4))
- **format:** normalize algorithm2e statement spacing ([`aaff9b9`](https://github.com/jolars/badness/commit/aaff9b96397c3f324231eec8e30bd7360165196c)), fixes [#193](https://github.com/jolars/badness/issues/193)
- **lsp:** broaden command completion kinds ([`5474ca2`](https://github.com/jolars/badness/commit/5474ca245b7c5393ef97ae4801c06a4020ab3dc3)), refs [#190](https://github.com/jolars/badness/issues/190)

## [0.10.0](https://github.com/jolars/badness/compare/badness-parser-v0.9.0...badness-parser-v0.10.0) (2026-09-21)

### Features
- **lsp:** add expl3 completion ([`17ab28b`](https://github.com/jolars/badness/commit/17ab28b91a0a92924a0469a05d88b54a11396403))

### Bug Fixes
- **linter:** avoid uncertain duplicate warnings ([`3dfe033`](https://github.com/jolars/badness/commit/3dfe033132b687f564294ca6e3c7c26687c8543d)), fixes [#185](https://github.com/jolars/badness/issues/185)
- **parser:** capture xparse `c` environment bodies ([`a3558a5`](https://github.com/jolars/badness/commit/a3558a5c054821ee48b2ee1a7e38b0e1f81c146c)), fixes [#184](https://github.com/jolars/badness/issues/184)

## [0.9.0](https://github.com/jolars/badness/compare/badness-parser-v0.8.1...badness-parser-v0.9.0) (2026-09-03)

### Features
- **config:** publish JSON schema ([`f83cacd`](https://github.com/jolars/badness/commit/f83cacd8c526d31c4f321e818e18fbd838e4a02d))

### Bug Fixes
- **parser:** parse long mixed optionals ([`38adc16`](https://github.com/jolars/badness/commit/38adc16dd07b4b6d85820f31dd63dd86eed6a567))
- **formatter:** format empheq as math ([`e7a2140`](https://github.com/jolars/badness/commit/e7a21409a0164e27003b95521fcf19add3d719ee)), fixes [#172](https://github.com/jolars/badness/issues/172)

## [0.8.1](https://github.com/jolars/badness/compare/badness-parser-v0.8.0...badness-parser-v0.8.1) (2026-08-31)

### Bug Fixes
- **formatter:** attach citations to sentences ([`57e9bb8`](https://github.com/jolars/badness/commit/57e9bb8c25ff4315de9f4d978c930c7b41c21c15)), fixes [#163](https://github.com/jolars/badness/issues/163)

## [0.8.0](https://github.com/jolars/badness/compare/badness-parser-v0.7.0...badness-parser-v0.8.0) (2026-08-28)

### Features
- **lsp:** add Beamer frame symbols ([`11f2a76`](https://github.com/jolars/badness/commit/11f2a76ac0f8980aa721bfb544028a4265354cc0))

## [0.7.0](https://github.com/jolars/badness/compare/badness-parser-v0.6.0...badness-parser-v0.7.0) (2026-08-27)

### Features
- **formatter:** split environment keyvals ([`3ea1412`](https://github.com/jolars/badness/commit/3ea14126ad154a33deab073d1142524370a29174))

## [0.6.0](https://github.com/jolars/badness/compare/badness-parser-v0.5.0...badness-parser-v0.6.0) (2026-08-26)

### Features
- report inert suppression directives ([`70e57f7`](https://github.com/jolars/badness/commit/70e57f7818117d3e7c985dcf468685354a8cbcf2))
- **lint:** check minipage caption labels ([`6ea84bd`](https://github.com/jolars/badness/commit/6ea84bd9fbdefdbb62363ad28746137d5d81f619))
- **linter:** warn on retired suppressions ([`7c30f9d`](https://github.com/jolars/badness/commit/7c30f9de47c1374239e46a4fec33f04b21254856))

### Bug Fixes
- **formatter:** treat gathered as math ([`b31668c`](https://github.com/jolars/badness/commit/b31668c5cd9ce580ccc5d03514c94db62569fcb9))
- support Rust 1.94 ([`a7afd67`](https://github.com/jolars/badness/commit/a7afd671f94f11b0fda1931dc9eef7ba98b67679))

## [0.5.0](https://github.com/jolars/badness/compare/badness-parser-v0.4.0...badness-parser-v0.5.0) (2026-08-25)

### Features
- collect labels from environment options ([`df6f1f3`](https://github.com/jolars/badness/commit/df6f1f3eb336f906c0388794c7863f38a1714304))
- add command declarations ([`c9effb8`](https://github.com/jolars/badness/commit/c9effb8ffa84d52c3043a4e25d5dfe9921194d64))

### Bug Fixes
- **parser:** close citation command set ([`e10aa54`](https://github.com/jolars/badness/commit/e10aa540cc1cb281bba6308e54a4847b6e4045a1))
- **formatter:** wrap long citation lists ([`8dbca9e`](https://github.com/jolars/badness/commit/8dbca9e4800b816424eee26c71fa747d475b3c67))
- honor curated ref/cite families in declarations ([`a3aa4ba`](https://github.com/jolars/badness/commit/a3aa4bab04ebd14960ea8cc18efc67d125513b86))

### Performance Improvements
- firewall declarations by parse and semantic tier ([`ef61239`](https://github.com/jolars/badness/commit/ef61239fa203af274d8de25479dd2fff72a2e49f))

## [0.4.0](https://github.com/jolars/badness/compare/badness-parser-v0.3.0...badness-parser-v0.4.0) (2026-08-24)

### Features
- add LSP memory benchmark ([`9a975d7`](https://github.com/jolars/badness/commit/9a975d7dcee69bc143a90ecff041b36d5de356c2))
- **parser:** reparse math fragments ([`4638eb5`](https://github.com/jolars/badness/commit/4638eb5a644019235ef976420e58f47834354fc2))
- add semantic math atom classification ([`3889311`](https://github.com/jolars/badness/commit/388931180fec563d358aef9d2d20f8d6993ddaf1))
- **parser:** add argument domains ([`f7f4b01`](https://github.com/jolars/badness/commit/f7f4b011661f0106028c5e75896096b9b310f4d4))

### Bug Fixes
- **parser:** consume CRLF control symbols atomically ([`20dd182`](https://github.com/jolars/badness/commit/20dd18273e2aec5862abbb5d2d2f945b74467968))
- **parser:** parse alignment char constants ([`78f3cd9`](https://github.com/jolars/badness/commit/78f3cd962b17379141efda3067495df8723f1b67))
- **parser:** guard expl3 mode boundaries ([`08c0387`](https://github.com/jolars/badness/commit/08c0387ec0cad42ad04782d2175f5e61ef294fa3))
- **parser:** unwind environment gate mismatches ([`6398829`](https://github.com/jolars/badness/commit/6398829dde0e22ed7680ca270f846fffd30c5d8d))
- **parser:** gate math environments in groups ([`b221ccd`](https://github.com/jolars/badness/commit/b221ccda0f983ad3ce512d59d8152f63b667a2ad))
- **parser:** tighten catcode signal ([`834c7b6`](https://github.com/jolars/badness/commit/834c7b65b6ab319430e1ed86fdb62582f3b61812))
- **parser:** pass plain braces through optionals ([`82b30f1`](https://github.com/jolars/badness/commit/82b30f17190f935432c3df59fc6428ed33003562))
- **parser:** parse href URLs verbatim ([`03ad84f`](https://github.com/jolars/badness/commit/03ad84f6d78307d155a543b52047e6fc33591d51))
- **parser:** preserve argument mode semantics ([`63aefa8`](https://github.com/jolars/badness/commit/63aefa8e626f9e7e1012ca02ab0370440441c5b2))
- **parser:** honor TeX script atom boundaries ([`e6131b6`](https://github.com/jolars/badness/commit/e6131b69e1df9f3fed25af772fce803655b3e88d))

## [0.3.0](https://github.com/jolars/badness/compare/badness-parser-v0.2.0...badness-parser-v0.3.0) (2026-08-20)

### Breaking changes
- **parser:** pair one-sided environment aliases ([`d757cdc`](https://github.com/jolars/badness/commit/d757cdca2dd65809ebd7f08f0e3e288e5036c45c)), closes [#117](https://github.com/jolars/badness/issues/117)
- **parser:** arity-directed expl3 attachment (#119) ([`5f2f9d8`](https://github.com/jolars/badness/commit/5f2f9d8d7d1abd93b054616e34ed07aa121da662))

### Features
- **parser:** intra-file incremental reparse (#130) ([`393e0c3`](https://github.com/jolars/badness/commit/393e0c3e85b10226e58afb7b37f78cfe535dd9fd))
- **parser:** pair one-sided environment aliases ([`d757cdc`](https://github.com/jolars/badness/commit/d757cdca2dd65809ebd7f08f0e3e288e5036c45c)), closes [#117](https://github.com/jolars/badness/issues/117)
- **parser:** arity-directed expl3 attachment (#119) ([`5f2f9d8`](https://github.com/jolars/badness/commit/5f2f9d8d7d1abd93b054616e34ed07aa121da662))
- **formatter:** wrap picture statements at TikZ unit boundaries ([`5079f96`](https://github.com/jolars/badness/commit/5079f9607c5c8fcc9d021ba5b270347f7c6af524))
- **formatter:** hang statement continuations in picture bodies ([`5266aba`](https://github.com/jolars/badness/commit/5266aba65c4f0caa2cf5deebe8925ef70c9b9689))
- **parser:** wrap picture-body statements in STATEMENT nodes ([`abb16f4`](https://github.com/jolars/badness/commit/abb16f4948aea7e275cdba622ab4571701cd7682))

### Bug Fixes
- **parser:** isolate command definition names ([`8d6e274`](https://github.com/jolars/badness/commit/8d6e274957da4781668e25d9f2cd8261ee87cd34)), fixes [#133](https://github.com/jolars/badness/issues/133)
- preserve dtx documentation math ([`de0c54c`](https://github.com/jolars/badness/commit/de0c54cbedb2ae7cea6ab55204278fdd5bf2a49f)), fixes [#138](https://github.com/jolars/badness/issues/138)
- add ControlSequence ([`c2fb13d`](https://github.com/jolars/badness/commit/c2fb13d1190ff9aa7da5eca94e531059a751da21))
- **parser:** preserve def dollar delimiters ([`2381bc5`](https://github.com/jolars/badness/commit/2381bc56a3ff38ee9284e50ce33a962fc5881eae)), fixes [#129](https://github.com/jolars/badness/issues/129)

## [0.2.0](https://github.com/jolars/badness/compare/badness-parser-v0.1.1...badness-parser-v0.2.0) (2026-08-14)

### Features
- **config:** declare environments in `badness.toml` (#115) ([`a80b5af`](https://github.com/jolars/badness/commit/a80b5af3a42d8587cd323eb7f3e7bbdb4e20da5b))
- **formatter:** lay out picture bodies as statements ([`b437091`](https://github.com/jolars/badness/commit/b4370913f7bda378a41ca5b10c4ab01eb1cee35c)), closes [#114](https://github.com/jolars/badness/issues/114)
- **linter:** add `% badness-lint` suppression directives ([`c03114d`](https://github.com/jolars/badness/commit/c03114d711e15157c22d7fc98c928e13da5f1285)), refs [#114](https://github.com/jolars/badness/issues/114)
- **formatter:** add suppression comment directives ([`1810cde`](https://github.com/jolars/badness/commit/1810cdedaf0e8290a0ab04e28ba0f4360f4f282e)), refs [#114](https://github.com/jolars/badness/issues/114)
- **formatter:** segment a mandatory keyval group ([`d79ec73`](https://github.com/jolars/badness/commit/d79ec73a7cef2317880cd33b2eac98725cd05f8a))
- **semantic:** add curated block-level command property ([`c54a5ff`](https://github.com/jolars/badness/commit/c54a5ffce69c459a39415a23ab210b5530fcdd37))
- **parser:** pair user-defined environment delimiters ([`2bbff60`](https://github.com/jolars/badness/commit/2bbff600db873eb5c61008972924b318b7f01d4e)), closes [#109](https://github.com/jolars/badness/issues/109)
- **formatter:** lay conditionals out all-or-nothing ([`ed84bfe`](https://github.com/jolars/badness/commit/ed84bfef3441f467d40737bd12255dfcefbd6b71))
- **parser:** gated `CONDITIONAL` node for `\if…\else…\or…\fi` ([`e0ca4ef`](https://github.com/jolars/badness/commit/e0ca4ef71e149ff715d59fb13afdbd973221d622))
- **bib:** parse and preserve `%` comments ([`e005cc9`](https://github.com/jolars/badness/commit/e005cc96242ca01d886e18c2e32ccd027f8471c3))
- **formatter:** explode sibling-attached expl3 branches ([`d3fc51a`](https://github.com/jolars/badness/commit/d3fc51a9c5f7e8274e3cca8db885be1cc4831d77))
- **formatter:** expand optional arguments to the width ([`4c28ba4`](https://github.com/jolars/badness/commit/4c28ba4898ee417516acbc168b62388c3e3ba6d5))

### Bug Fixes
- **parser:** break every gate's run at a docstrip guard ([`d682e8f`](https://github.com/jolars/badness/commit/d682e8f6e648695a32f8a3502d3afb42f8b015ee))
- **parser:** harden environment-alias pairing ([`84f11a2`](https://github.com/jolars/badness/commit/84f11a2a3fbc931fbe19cf87e3d9ba125e35323d))

### Performance Improvements
- **parser:** answer `on_doc_margin_line` from a pre-scan ([`930380b`](https://github.com/jolars/badness/commit/930380b14671b5e0148af0fcfe99830e1f14a1da))
- **parser:** one batch driver for all nine shape gates (#113) ([`9e01ee5`](https://github.com/jolars/badness/commit/9e01ee557378bd11bde3f792be0b4de00ae75eca))
- **parser:** bound the environment-alias closer scan ([`ae83909`](https://github.com/jolars/badness/commit/ae83909940c2d1fba88f1e05aa05e461915f337a))

## [0.1.1](https://github.com/jolars/badness/compare/badness-parser-v0.1.0...badness-parser-v0.1.1) (2026-08-07)

### Bug Fixes
- **formatter:** accept a relation as an expl3 `N` slot ([`4a3d92b`](https://github.com/jolars/badness/commit/4a3d92b908081b34c0899f471efabe8d573e3c3e)), closes [#106](https://github.com/jolars/badness/issues/106)
- **formatter:** gate the expl3 forced-break dispatch in fallback lines ([`7437f69`](https://github.com/jolars/badness/commit/7437f692b549ef64f7450e4e63450ba09943181b))
- **linter:** skip parameter-template keys in key scans ([`928aa4a`](https://github.com/jolars/badness/commit/928aa4ace51aa193430a1445f9d7d6afacff8f2e)), closes [#104](https://github.com/jolars/badness/issues/104)
