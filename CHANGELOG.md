# Changelog

## [1.38.0](https://github.com/peetzweg/opendisplay/compare/v1.37.1...v1.38.0) (2027-01-02)


### Features

* **site:** add featured YouTube videos and move Wall of love above How it works ([#669](https://github.com/peetzweg/opendisplay/issues/669)) ([54e7b09](https://github.com/peetzweg/opendisplay/commit/54e7b09a862cfa7e708decc7a3cc0bb024142f26))


### Bug Fixes

* **android:** track the release version for Gradle and F-Droid ([#621](https://github.com/peetzweg/opendisplay/issues/621)) ([3b92c3c](https://github.com/peetzweg/opendisplay/commit/3b92c3cc724319d5d02adad3eaf279dc9dc15003))

## [1.37.1](https://github.com/peetzweg/opendisplay/compare/v1.37.0...v1.37.1) (2026-12-16)


### Bug Fixes

* **mac:** stop encoding the cursor to TIFF on every sprite poll tick ([#604](https://github.com/peetzweg/opendisplay/issues/604)) ([647bb3a](https://github.com/peetzweg/opendisplay/commit/647bb3affd6b685a359b174415f581ee99d6a9c8))
* **site:** say Donate instead of Support on the donation buttons ([#607](https://github.com/peetzweg/opendisplay/issues/607)) ([77034a8](https://github.com/peetzweg/opendisplay/commit/77034a823d847504aa2aba8b201c2b25ac3d9572))

## [1.37.0](https://github.com/peetzweg/opendisplay/compare/v1.36.0...v1.37.0) (2026-12-16)


### Features

* **windows:** native Windows sender ([#592](https://github.com/peetzweg/opendisplay/issues/592)) ([2815153](https://github.com/peetzweg/opendisplay/commit/28151533a542d8b585d459c92cec879ca6537372))

## [1.36.0](https://github.com/peetzweg/opendisplay/compare/v1.35.0...v1.36.0) (2026-12-15)


### Features

* **mac:** show the push through the portal edge as a drop of glass, and use the short push everywhere ([#593](https://github.com/peetzweg/opendisplay/issues/593)) ([d60c13f](https://github.com/peetzweg/opendisplay/commit/d60c13f15470e18df070106396b6d90c04af3637))
* **site:** direct Windows downloads and a Mac docs section ([#598](https://github.com/peetzweg/opendisplay/issues/598)) ([544e857](https://github.com/peetzweg/opendisplay/commit/544e857dca24a3f85387a16e512492f8c8c899db))

## [1.35.0](https://github.com/peetzweg/opendisplay/compare/v1.34.0...v1.35.0) (2026-12-14)


### Features

* **mac:** illustrated drag-to-Applications window in the DMGs ([#517](https://github.com/peetzweg/opendisplay/issues/517)) ([3c59a7a](https://github.com/peetzweg/opendisplay/commit/3c59a7a1e3c16305f0ec3a73016179ffecdb4e70))
* new app icon everywhere ([#599](https://github.com/peetzweg/opendisplay/issues/599)) ([be3db11](https://github.com/peetzweg/opendisplay/commit/be3db11587cd4534c9053eefa267283bb65be81d))

## [1.34.0](https://github.com/peetzweg/opendisplay/compare/v1.33.0...v1.34.0) (2026-12-14)


### Features

* **windows:** native Windows receiver ([#416](https://github.com/peetzweg/opendisplay/issues/416)) ([4cb7344](https://github.com/peetzweg/opendisplay/commit/4cb73443f8469816ed3bd0e8eb975b2a3fd5fc3e))

## [1.33.0](https://github.com/peetzweg/opendisplay/compare/v1.32.0...v1.33.0) (2026-12-11)


### Features

* **mac:** share the sender's mouse and keyboard with a Mac receiver over the cable ([#565](https://github.com/peetzweg/opendisplay/issues/565)) ([f907a3f](https://github.com/peetzweg/opendisplay/commit/f907a3f6722eccda276a72e36e84b58e3da09c4c))


### Bug Fixes

* **mac:** the receiver's menu bar slides in as soon as the shared pointer arrives ([#574](https://github.com/peetzweg/opendisplay/issues/574)) ([028979b](https://github.com/peetzweg/opendisplay/commit/028979b2611d6550fb0b32cf87e83aba6e1840e4))

## [1.32.0](https://github.com/peetzweg/opendisplay/compare/v1.31.1...v1.32.0) (2026-12-09)


### Features

* **web:** redesign the landing page ([#549](https://github.com/peetzweg/opendisplay/issues/549)) ([29500ca](https://github.com/peetzweg/opendisplay/commit/29500ca693556b81befa4a397a9745620dfddcea))


### Bug Fixes

* **android:** show a 60 fps stream evenly on 120 Hz screens ([#532](https://github.com/peetzweg/opendisplay/issues/532)) ([cc382f6](https://github.com/peetzweg/opendisplay/commit/cc382f6836eeef9b1b411e00ce21baa18e55d19e))
* **ios:** keep ProMotion panels at 120 Hz while a stream is shown ([#531](https://github.com/peetzweg/opendisplay/issues/531)) ([7fab456](https://github.com/peetzweg/opendisplay/commit/7fab4561acfca264823bcb698a262d7d1d009cf1))
* **mac:** rebuild the encoder when a session rejects every frame ([#536](https://github.com/peetzweg/opendisplay/issues/536)) ([8b8f1f6](https://github.com/peetzweg/opendisplay/commit/8b8f1f664d233439753f288983b5797c69e9f087))
* **web:** describe the demo videos for search ([#560](https://github.com/peetzweg/opendisplay/issues/560)) ([4318afb](https://github.com/peetzweg/opendisplay/commit/4318afb73e1f1e2b37953d4537fb02394d77c66f))
* **web:** landing page accessibility to 100 ([#556](https://github.com/peetzweg/opendisplay/issues/556)) ([405df64](https://github.com/peetzweg/opendisplay/commit/405df646e8275ff5a6537d3b70af9eaa31af8f51))

## [1.31.1](https://github.com/peetzweg/opendisplay/compare/v1.31.0...v1.31.1) (2026-12-05)


### Bug Fixes

* **linux:** stop a frozen receiver from hanging the sender ([#543](https://github.com/peetzweg/opendisplay/issues/543)) ([b85e5f6](https://github.com/peetzweg/opendisplay/commit/b85e5f65e2886ae7877aee1627a27878b642b4fa))

## [1.31.0](https://github.com/peetzweg/opendisplay/compare/v1.30.3...v1.31.0) (2026-12-02)


### Features

* **linux:** connect to an iPhone or iPad over a USB cable (usbmuxd) ([#451](https://github.com/peetzweg/opendisplay/issues/451)) ([d08f33f](https://github.com/peetzweg/opendisplay/commit/d08f33f779dae61d94e65ac2e795ff93978ba690))
* **linux:** X11 backend for od-sender ([#461](https://github.com/peetzweg/opendisplay/issues/461)) ([88d7f02](https://github.com/peetzweg/opendisplay/commit/88d7f022a9c8a6ab0e866e202d0ee1c291c0f920))
* **web:** replace the demo section with a wall of love ([#537](https://github.com/peetzweg/opendisplay/issues/537)) ([df65202](https://github.com/peetzweg/opendisplay/commit/df65202ead1009e6d65ebebbf1f2f54abb95c808))


### Bug Fixes

* **linux:** connect the PipeWire consumer before waiting for GNOME 48's monitor ([#472](https://github.com/peetzweg/opendisplay/issues/472)) ([bda9803](https://github.com/peetzweg/opendisplay/commit/bda9803f0a11ae1224d31b6dbbade42e9757c709))
* **linux:** show the stream in X11 sessions on the receiver ([#538](https://github.com/peetzweg/opendisplay/issues/538)) ([528d018](https://github.com/peetzweg/opendisplay/commit/528d01876caca244e588c9a402a20d2dad033ec1))
* **linux:** update FFmpeg bindings for FFmpeg 9.1 ([#510](https://github.com/peetzweg/opendisplay/issues/510)) ([fd5076e](https://github.com/peetzweg/opendisplay/commit/fd5076e3d0d20b08a1798c6b2d364400e3f056f7))
* **mac:** declare a portrait size macOS honours for the virtual display ([#500](https://github.com/peetzweg/opendisplay/issues/500)) ([8568e18](https://github.com/peetzweg/opendisplay/commit/8568e1810e798532622b1e56dd9e17148f401eee))
* **mac:** stop leaking an encoder session on every capture recovery ([#522](https://github.com/peetzweg/opendisplay/issues/522)) ([3897251](https://github.com/peetzweg/opendisplay/commit/389725117f2ebc71ae5141fcb87a928ac4cd8a30))
* restore analytics on new service domain ([#511](https://github.com/peetzweg/opendisplay/issues/511)) ([7f61aeb](https://github.com/peetzweg/opendisplay/commit/7f61aeb619a93c3a5b310107cdd7029c8708e433))

## [1.30.3](https://github.com/peetzweg/opendisplay/compare/v1.30.2...v1.30.3) (2026-11-14)


### Bug Fixes

* **mac:** declare a physical size macOS 26.1 accepts for the virtual display ([#480](https://github.com/peetzweg/opendisplay/issues/480)) ([91b8783](https://github.com/peetzweg/opendisplay/commit/91b87838a8a10309b9378595a6deb31dddaff711))
* **mac:** dial receivers without the system proxy ([#483](https://github.com/peetzweg/opendisplay/issues/483)) ([ac3b3cb](https://github.com/peetzweg/opendisplay/commit/ac3b3cbfee848807a1a2219b30003b2f612aafb6))

## [1.30.2](https://github.com/peetzweg/opendisplay/compare/v1.30.1...v1.30.2) (2026-11-06)


### Bug Fixes

* **linux:** convert captured frames in their own byte order ([#457](https://github.com/peetzweg/opendisplay/issues/457)) ([245e78b](https://github.com/peetzweg/opendisplay/commit/245e78b22702846ffa198de9a91feee28e71e723))
* **mac:** keep asking an Android phone that adb holds, instead of giving up ([#466](https://github.com/peetzweg/opendisplay/issues/466)) ([710c45c](https://github.com/peetzweg/opendisplay/commit/710c45c8fdd99cf972b39d4f6ff8311366394ff4))
* **mac:** say why WiFi discovery finds no devices ([#465](https://github.com/peetzweg/opendisplay/issues/465)) ([5e4ff50](https://github.com/peetzweg/opendisplay/commit/5e4ff50000decb66cfc764bc26b82a557fedcd1d))

## [1.30.1](https://github.com/peetzweg/opendisplay/compare/v1.30.0...v1.30.1) (2026-10-29)


### Bug Fixes

* **ios:** build the App Store app with Xcode 27.1 so iPhone Duo runs full screen ([#449](https://github.com/peetzweg/opendisplay/issues/449)) ([b590431](https://github.com/peetzweg/opendisplay/commit/b5904315e81ad1baf01e93d337920f65f2c372d0))

## [1.30.0](https://github.com/peetzweg/opendisplay/compare/v1.29.0...v1.30.0) (2026-10-27)


### Features

* follow iPhone Duo folds and Split View, and switch the Mac desktop in half a second ([#357](https://github.com/peetzweg/opendisplay/issues/357)) ([97a0d30](https://github.com/peetzweg/opendisplay/commit/97a0d3072463f9909ea2015611f72ce69597b0b2))

## [1.29.0](https://github.com/peetzweg/opendisplay/compare/v1.28.2...v1.29.0) (2026-10-27)


### Features

* **linux:** find receivers over Tailscale when Bonjour finds none ([#435](https://github.com/peetzweg/opendisplay/issues/435)) ([608f6e9](https://github.com/peetzweg/opendisplay/commit/608f6e9d9872e1c57175e7f0f49b8af3cce88322))


### Bug Fixes

* **linux:** back off check_frozen rebuilds while nothing is shown ([#430](https://github.com/peetzweg/opendisplay/issues/430)) ([dff403d](https://github.com/peetzweg/opendisplay/commit/dff403d3f2815ad31d6748a380b7b17c71595531))
* **linux:** park receiver newcomers until they send bytes ([#436](https://github.com/peetzweg/opendisplay/issues/436)) ([d839c36](https://github.com/peetzweg/opendisplay/commit/d839c36696dbc25ddcf0e373b46e037946c1d3b8))
* **linux:** report a missing V4L2 encoder as not present, not as an error ([#434](https://github.com/peetzweg/opendisplay/issues/434)) ([17da93e](https://github.com/peetzweg/opendisplay/commit/17da93e4340fc9520c88c589a151a9f3aadf63ff))

## [1.28.2](https://github.com/peetzweg/opendisplay/compare/v1.28.1...v1.28.2) (2026-10-27)


### Bug Fixes

* **linux:** hang up gracefully after sleeping and closing ([#426](https://github.com/peetzweg/opendisplay/issues/426)) ([dd5fb8f](https://github.com/peetzweg/opendisplay/commit/dd5fb8fbcac799bc6db6ae8d6c2f41d2aeaaac2c))
* **linux:** keep presenting after a decoder reset on GL/GTK sinks ([#427](https://github.com/peetzweg/opendisplay/issues/427)) ([3252837](https://github.com/peetzweg/opendisplay/commit/325283711f63a6ae3ec458542f9e8143c23eba8c))
* **linux:** send GNOME touch in layout units, not physical pixels ([#428](https://github.com/peetzweg/opendisplay/issues/428)) ([682559e](https://github.com/peetzweg/opendisplay/commit/682559ef9047f9c2964c652736773e3cd6067fd8))

## [1.28.1](https://github.com/peetzweg/opendisplay/compare/v1.28.0...v1.28.1) (2026-10-27)


### Bug Fixes

* **mac:** only ask Android-looking USB devices for accessory mode ([#424](https://github.com/peetzweg/opendisplay/issues/424)) ([bcf8e2b](https://github.com/peetzweg/opendisplay/commit/bcf8e2b3706029783d81cd2b4367350203677329))

## [1.28.0](https://github.com/peetzweg/opendisplay/compare/v1.27.0...v1.28.0) (2026-10-24)


### Features

* connect Android over USB without adb ([#225](https://github.com/peetzweg/opendisplay/issues/225)) ([e8a7f0f](https://github.com/peetzweg/opendisplay/commit/e8a7f0fee2b260f3ac18462f1e788ab9dc7b7072))


### Bug Fixes

* **linux:** give the receiver's cursor sprite a transparent background ([#386](https://github.com/peetzweg/opendisplay/issues/386)) ([b9c5aca](https://github.com/peetzweg/opendisplay/commit/b9c5aca08eb8782e564fd02e9bc1e18bfef2a710))

## [1.27.0](https://github.com/peetzweg/opendisplay/compare/v1.26.0...v1.27.0) (2026-10-24)


### Features

* **android:** Android receiver app ([#405](https://github.com/peetzweg/opendisplay/issues/405)) ([b664802](https://github.com/peetzweg/opendisplay/commit/b664802f519463f6dd113e689ace1af8a152b609))
* **mac:** connect cabled Android devices through adb ([#404](https://github.com/peetzweg/opendisplay/issues/404)) ([df1872a](https://github.com/peetzweg/opendisplay/commit/df1872ae1ed0a4980be42ecb5e74c7d27afe4e63))
* **site:** "On this page" outline on docs pages ([113aacd](https://github.com/peetzweg/opendisplay/commit/113aacdf3e80e7f029875337e4ee84eb132347a1))
* **site:** Linux beta and a prerendered /docs section ([#396](https://github.com/peetzweg/opendisplay/issues/396)) ([f12f6fa](https://github.com/peetzweg/opendisplay/commit/f12f6fa2d515eeaa149ad54f922156193b08ef5b))
* **site:** Third-party link in the docs header ([7ca036c](https://github.com/peetzweg/opendisplay/commit/7ca036c13753c9149068ad252c030abbc9308bfe))


### Bug Fixes

* **mac:** re-attach a capture that delivers another display ([#393](https://github.com/peetzweg/opendisplay/issues/393)) ([cde4fc8](https://github.com/peetzweg/opendisplay/commit/cde4fc81bbb184baccaef5687ec249be662311b1)), closes [#391](https://github.com/peetzweg/opendisplay/issues/391)
* **mac:** renumber virtual displays in creation order on a unit clash ([#399](https://github.com/peetzweg/opendisplay/issues/399)) ([5de4252](https://github.com/peetzweg/opendisplay/commit/5de42527b8abc08b93ea688798d4efa34dc5db23)), closes [#391](https://github.com/peetzweg/opendisplay/issues/391)
* **mac:** start the arrangement restore window on the first tick ([#392](https://github.com/peetzweg/opendisplay/issues/392)) ([1522cd2](https://github.com/peetzweg/opendisplay/commit/1522cd22699b21932d69c718b4afc18bee45d546)), closes [#390](https://github.com/peetzweg/opendisplay/issues/390)
* **site:** short Linux cards; receivers two per row ([#400](https://github.com/peetzweg/opendisplay/issues/400)) ([6f4b474](https://github.com/peetzweg/opendisplay/commit/6f4b474bee767ca377a76a03a59c57153b310b2f))

## [1.26.0](https://github.com/peetzweg/opendisplay/compare/v1.25.0...v1.26.0) (2026-10-22)


### Features

* **linux:** Linux sender and receiver (beta) ([#298](https://github.com/peetzweg/opendisplay/issues/298)) ([195d823](https://github.com/peetzweg/opendisplay/commit/195d8233ab06f034ba7ce63db3479e591e465335))
* **site:** Android receiver public beta ([#379](https://github.com/peetzweg/opendisplay/issues/379)) ([839c3ce](https://github.com/peetzweg/opendisplay/commit/839c3ce5b695e874d3aff3c9fc66239fa69b746b))
* **site:** animated og:video splash ([#385](https://github.com/peetzweg/opendisplay/issues/385)) ([e2cc20d](https://github.com/peetzweg/opendisplay/commit/e2cc20d920e9ba4634d2168745e67611c7d79e66))
* **site:** QR code for the Android beta ([#381](https://github.com/peetzweg/opendisplay/issues/381)) ([819e95d](https://github.com/peetzweg/opendisplay/commit/819e95dfcbb9ce6be7629fc3e8b396f1f37afb63))

## [1.25.0](https://github.com/peetzweg/opendisplay/compare/v1.24.0...v1.25.0) (2026-10-01)


### Features

* **ios:** tidy idle screen, rate prompt and About links ([#350](https://github.com/peetzweg/opendisplay/issues/350)) ([472e785](https://github.com/peetzweg/opendisplay/commit/472e785a619e71373d4dfd9205ee13d100ac0da4))
* **mac:** per-device Display size on the sender ([#347](https://github.com/peetzweg/opendisplay/issues/347)) ([a930071](https://github.com/peetzweg/opendisplay/commit/a9300712e97185608b21b7e8a12bf5e7f35fdbbd))
* **mac:** sender decides the desktop from hello.panel ([#345](https://github.com/peetzweg/opendisplay/issues/345)) ([f0d211a](https://github.com/peetzweg/opendisplay/commit/f0d211a0615c4adef31d57fb88a836c18c4af891))


### Bug Fixes

* **mac:** Display size popover hugs its content, captions show only the size ([#352](https://github.com/peetzweg/opendisplay/issues/352)) ([b3c909a](https://github.com/peetzweg/opendisplay/commit/b3c909adbf2e13710718cbec7f371d068e5d5be4))
* **mac:** keep small iPhones at 2x with the macOS minimum ([#346](https://github.com/peetzweg/opendisplay/issues/346)) ([d24afad](https://github.com/peetzweg/opendisplay/commit/d24afad70333cd83b14412305522b8ee62c30db0))

## [1.24.0](https://github.com/peetzweg/opendisplay/compare/v1.23.0...v1.24.0) (2026-09-30)


### Features

* **mac:** auto-connect a Mac receiver when the cable is plugged in ([#338](https://github.com/peetzweg/opendisplay/issues/338)) ([42ad6fb](https://github.com/peetzweg/opendisplay/commit/42ad6fbdb4b9f9f1da29d11afd60b44cf7628cd4))
* **receiver:** shut down a cabled Mac receiver from the sender ([#332](https://github.com/peetzweg/opendisplay/issues/332)) ([d2dfb3f](https://github.com/peetzweg/opendisplay/commit/d2dfb3f744d020f66f60956c52ed4f4dc7c4a3b2))


### Bug Fixes

* **mac:** show Retry only on a failed session ([#335](https://github.com/peetzweg/opendisplay/issues/335)) ([c27e538](https://github.com/peetzweg/opendisplay/commit/c27e538c0cb86b075e7129a176a163654627efe4))

## [1.23.0](https://github.com/peetzweg/opendisplay/compare/v1.22.1...v1.23.0) (2026-09-30)


### Features

* **video:** use HEVC automatically when both sides support it in hardware ([#325](https://github.com/peetzweg/opendisplay/issues/325)) ([91ca272](https://github.com/peetzweg/opendisplay/commit/91ca272debd4615d134f18a5bc98f0ef8a236544))

## [1.22.1](https://github.com/peetzweg/opendisplay/compare/v1.22.0...v1.22.1) (2026-09-29)


### Bug Fixes

* **mac:** capture the virtual display 1:1 when the stream is smaller than the panel ([#323](https://github.com/peetzweg/opendisplay/issues/323)) ([f244d63](https://github.com/peetzweg/opendisplay/commit/f244d63025d66fd8dcfbddffc2beceab0eb43ee2)), closes [#322](https://github.com/peetzweg/opendisplay/issues/322)
* **mac:** keep the session through display sleep and screen lock ([#320](https://github.com/peetzweg/opendisplay/issues/320)) ([09e717e](https://github.com/peetzweg/opendisplay/commit/09e717edf3ed795869fc8c5a5b094dabb95701d6))

## [1.22.0](https://github.com/peetzweg/opendisplay/compare/v1.21.0...v1.22.0) (2026-09-23)


### Features

* **receiver:** enter fullscreen when streaming starts ([#304](https://github.com/peetzweg/opendisplay/issues/304)) ([04f33ad](https://github.com/peetzweg/opendisplay/commit/04f33adb1a34f07b4bfa088eb12b9a14384239c0))


### Bug Fixes

* **readme:** use a transparent app icon ([#305](https://github.com/peetzweg/opendisplay/issues/305)) ([71ed45d](https://github.com/peetzweg/opendisplay/commit/71ed45d907012a58beae225449822f04c9bf0b45))

## [1.21.0](https://github.com/peetzweg/opendisplay/compare/v1.20.0...v1.21.0) (2026-09-18)


### Features

* **ios:** lower deployment target to iOS 15 ([#291](https://github.com/peetzweg/opendisplay/issues/291)) ([4eef347](https://github.com/peetzweg/opendisplay/commit/4eef347e811d8b3610e012efb43065c6933083d9))

## [1.20.0](https://github.com/peetzweg/opendisplay/compare/v1.19.0...v1.20.0) (2026-09-18)


### Features

* **web:** add App Store QR and demo video ([#285](https://github.com/peetzweg/opendisplay/issues/285)) ([542eae4](https://github.com/peetzweg/opendisplay/commit/542eae4582641c932432a9d0c3673daf095b1c15))
* **web:** redesign sender and receiver downloads ([#264](https://github.com/peetzweg/opendisplay/issues/264)) ([d0ee974](https://github.com/peetzweg/opendisplay/commit/d0ee9745c94bf056f8b644d15cf1fc20e6eaf821))


### Bug Fixes

* **dev:** grayscale Debug icon instead of inverted ([#263](https://github.com/peetzweg/opendisplay/issues/263)) ([4a23a16](https://github.com/peetzweg/opendisplay/commit/4a23a16d8ef41518618839db937aa292af6043a4))
* **dev:** make Debug builds distinct (name + inverted icon) ([#261](https://github.com/peetzweg/opendisplay/issues/261)) ([238b0ff](https://github.com/peetzweg/opendisplay/commit/238b0ffa4b0475eecaccd4e01f9517df5e2eb632))
* **mac:** strictly validate CGDisplayIsInMirrorSet return value ([#142](https://github.com/peetzweg/opendisplay/issues/142)) ([#250](https://github.com/peetzweg/opendisplay/issues/250)) ([02b917e](https://github.com/peetzweg/opendisplay/commit/02b917e8e0425a0f439a5003030e2353703d569d))
* negotiate capability-safe stream configurations ([#288](https://github.com/peetzweg/opendisplay/issues/288)) ([d04a439](https://github.com/peetzweg/opendisplay/commit/d04a4396f121a985d6590e7e03ef41d01b813c6d))

## [1.19.0](https://github.com/peetzweg/opendisplay/compare/v1.18.0...v1.19.0) (2026-09-01)


### Features

* **mac:** full-pixel mirror capture and a receiver decode ceiling ([#258](https://github.com/peetzweg/opendisplay/issues/258)) ([f1f3ec5](https://github.com/peetzweg/opendisplay/commit/f1f3ec57540cb42325fc57d0f79b6a8d740744a5))

## [1.18.0](https://github.com/peetzweg/opendisplay/compare/v1.17.0...v1.18.0) (2026-09-01)


### Features

* **mac:** standalone OpenDisplay Receiver app, a spare Mac as a display ([#145](https://github.com/peetzweg/opendisplay/issues/145)) ([23b62b3](https://github.com/peetzweg/opendisplay/commit/23b62b3da59fbb3ce2836a29aec34c7f7bf71a1d))
* **web:** add coverage showcase ([#239](https://github.com/peetzweg/opendisplay/issues/239)) ([89d9902](https://github.com/peetzweg/opendisplay/commit/89d9902857e23c67c77b7e845ddbd7b8e99d4aea))

## [1.17.0](https://github.com/peetzweg/opendisplay/compare/v1.16.1...v1.17.0) (2026-08-20)


### Features

* **ios:** share the phone's connection log from Settings & Help ([#227](https://github.com/peetzweg/opendisplay/issues/227)) ([ba2ddb2](https://github.com/peetzweg/opendisplay/commit/ba2ddb2ceae30577a1d872f12425aa18a1cd3bde))


### Bug Fixes

* Honor the system capture stop and survive poisoned display identities ([#231](https://github.com/peetzweg/opendisplay/issues/231)) ([87b000b](https://github.com/peetzweg/opendisplay/commit/87b000b9906587d793c642e0dcd1b1032069f2e8))

## [1.16.1](https://github.com/peetzweg/opendisplay/compare/v1.16.0...v1.16.1) (2026-08-10)


### Bug Fixes

* Prevent Mac & iOS device displays from diverging due to dropped frames ([#207](https://github.com/peetzweg/opendisplay/issues/207)) ([c8b2417](https://github.com/peetzweg/opendisplay/commit/c8b24177cbab6df58bfc727873261c53a412cb89))

## [1.16.0](https://github.com/peetzweg/opendisplay/compare/v1.15.0...v1.16.0) (2026-08-08)


### Features

* **web:** add compatible apps section to the landing page ([#200](https://github.com/peetzweg/opendisplay/issues/200)) ([3d68908](https://github.com/peetzweg/opendisplay/commit/3d68908808d9b8bfe97a0bad3e1ce0e7e61f43df))


### Bug Fixes

* **mac:** fall back to a nil encoderSpecification when creation fails ([#197](https://github.com/peetzweg/opendisplay/issues/197)) ([#202](https://github.com/peetzweg/opendisplay/issues/202)) ([d9eb302](https://github.com/peetzweg/opendisplay/commit/d9eb302d4d25e2c72847420d5e462ff035520e49))
* **mac:** log rejected encodes instead of dropping them silently ([#118](https://github.com/peetzweg/opendisplay/issues/118)) ([215100d](https://github.com/peetzweg/opendisplay/commit/215100d09477712f75cfd6684a13cc6a68d0edc8))
* **mac:** preserve virtual displays across rotation ([#210](https://github.com/peetzweg/opendisplay/issues/210)) ([2a4abf7](https://github.com/peetzweg/opendisplay/commit/2a4abf7408866dec05e8461cf7086e8059cda877)), closes [#203](https://github.com/peetzweg/opendisplay/issues/203)
* **mac:** re-attach capture on stream death instead of full display rebuild ([#29](https://github.com/peetzweg/opendisplay/issues/29)) ([#157](https://github.com/peetzweg/opendisplay/issues/157)) ([ceebb2d](https://github.com/peetzweg/opendisplay/commit/ceebb2d46130c8aac912439279d7b1f71c851e31))

## [1.15.0](https://github.com/peetzweg/opendisplay/compare/v1.14.0...v1.15.0) (2026-08-02)


### Features

* **ios:** Apple Pencil input with pressure, tilt and proximity ([#163](https://github.com/peetzweg/opendisplay/issues/163)) ([1c857a4](https://github.com/peetzweg/opendisplay/commit/1c857a4ebd26080aedeba3086b7bee02a0a5a6c1))


### Bug Fixes

* **input:** stop two-finger scroll from firing a click ([#188](https://github.com/peetzweg/opendisplay/issues/188)) ([04590ed](https://github.com/peetzweg/opendisplay/commit/04590ed1871f533108d8a81f498df188c69f249c))
* **mac:** bound the log, throttle hot log paths, make it easy to send ([#180](https://github.com/peetzweg/opendisplay/issues/180)) ([19481a6](https://github.com/peetzweg/opendisplay/commit/19481a66aa7015eaf3830737bfb3cf43f105250d))

## [1.14.0](https://github.com/peetzweg/opendisplay/compare/v1.13.0...v1.14.0) (2026-07-30)


### Features

* **ios:** lower deployment target to iOS 16 ([#178](https://github.com/peetzweg/opendisplay/issues/178)) ([518b62d](https://github.com/peetzweg/opendisplay/commit/518b62d656a154f128f3e8bc677a9ad39004b7e5))

## [1.13.0](https://github.com/peetzweg/opendisplay/compare/v1.12.1...v1.13.0) (2026-07-21)


### Features

* end the session when the receiver sleeps, reconnect on wake ([#166](https://github.com/peetzweg/opendisplay/issues/166)) ([e7eb0e5](https://github.com/peetzweg/opendisplay/commit/e7eb0e57ede6bab10a31968dc66428cc266f9f9e))

## [1.12.1](https://github.com/peetzweg/opendisplay/compare/v1.12.0...v1.12.1) (2026-07-21)


### Performance Improvements

* reduce lag spikes when scrolling or drawing fast ([#162](https://github.com/peetzweg/opendisplay/issues/162)) ([0490441](https://github.com/peetzweg/opendisplay/commit/0490441cf147fe8c5f7d13e2f17333aae7544047))

## [1.12.0](https://github.com/peetzweg/opendisplay/compare/v0.11.0...v1.12.0) (2026-07-12)


### Features

* **ios:** add remote-config force-update gate ([#135](https://github.com/peetzweg/opendisplay/issues/135)) ([b4133f2](https://github.com/peetzweg/opendisplay/commit/b4133f25e27c6f8937b4cbf4b3985b82265068f7))
* **mac:** seamless transport switching between USB and WiFi ([8fecc3c](https://github.com/peetzweg/opendisplay/commit/8fecc3c4147da4778ce0111c55eb1aecd6bde22a))
* **protocol:** add version handshake on the wire ([#132](https://github.com/peetzweg/opendisplay/issues/132)) ([d506e6c](https://github.com/peetzweg/opendisplay/commit/d506e6cfc9c8ac43b5e56093ea5665df9426d86b))
* **web:** add four community posts to demo showcase ([3f13f9c](https://github.com/peetzweg/opendisplay/commit/3f13f9c0ef71fe666fadd46b48fe14887cba42c1))
* **web:** add Ko-fi support nudge banner under downloads ([10bfcdc](https://github.com/peetzweg/opendisplay/commit/10bfcdcceda08d6a948f14fed7e070cee717aba0))
* **web:** center hero Ko-fi nudge, move second to end of demo section ([d2256d4](https://github.com/peetzweg/opendisplay/commit/d2256d43e48292a4d4dd5297a8ece1b035430fdf))
* **web:** drop side borders on mobile Ko-fi nudge, keep top/bottom band ([2dd6b26](https://github.com/peetzweg/opendisplay/commit/2dd6b267514333394ffb4c8d54b0aa79ed17bc61))
* **web:** extract Ko-fi nudge into repeatable borderless SupportNudge section ([b12e00b](https://github.com/peetzweg/opendisplay/commit/b12e00b6202a5ec13995b5d9c278ce3f8db029e8))
* **web:** move Ko-fi nudge above downloads, drop hero support hint ([ca37938](https://github.com/peetzweg/opendisplay/commit/ca37938dc05767ffafd388dd223dab8a17ddd855))
* **web:** place sticky Ko-fi bar between hero and downloads section ([7c0f1e7](https://github.com/peetzweg/opendisplay/commit/7c0f1e776a41ef938a422e7c962dc9e5ee6a685a))
* **web:** revert Ko-fi nudge to centered bordered pill (drop full-width bar) ([a3e2b1d](https://github.com/peetzweg/opendisplay/commit/a3e2b1d1a12a9de5db57ea21485bf70341e6f111))
* **web:** show Ko-fi nudge both above (left) and below (centered) downloads ([66c1923](https://github.com/peetzweg/opendisplay/commit/66c192395f83e4c887fbbdc9d3870b5bd9a0ec91))
* **web:** single full-width sticky Ko-fi bar above downloads; unsticks at support; pointer cursor on support button ([2523672](https://github.com/peetzweg/opendisplay/commit/25236724858b49eac37b066571258f9fc449b6d2))
* **web:** sticky Ko-fi support nudge between hero and downloads ([15a18e7](https://github.com/peetzweg/opendisplay/commit/15a18e771303648563e968b2778895ac361fdc03))


### Bug Fixes

* **mac:** cancel virtual display retry on disconnect ([a131076](https://github.com/peetzweg/opendisplay/commit/a131076892780d0a9dcdc12aa9047d1240598999))
* **mac:** generation-guard the reconnect dial ([79452c7](https://github.com/peetzweg/opendisplay/commit/79452c7bef3e9b356d5e72b7401a8d4d9025cad2))
* **mac:** latest arrangement wins across orientation flips ([ad7800d](https://github.com/peetzweg/opendisplay/commit/ad7800dcb12a4557bd07a8481f7913da3b762fdd))
* **mac:** remember virtual display arrangement across reconnects ([72d4578](https://github.com/peetzweg/opendisplay/commit/72d45781c05ce9cf43e38476460e3b32977e17b6)), closes [#116](https://github.com/peetzweg/opendisplay/issues/116)
* **mac:** retry virtual display creation while a stale serial lingers ([8acc36c](https://github.com/peetzweg/opendisplay/commit/8acc36c3690351cd74541e0cf583c80c578435ef))


### Miscellaneous Chores

* release 1.12.0 ([5dc7b31](https://github.com/peetzweg/opendisplay/commit/5dc7b31ed6b3d6c19a4bebabe7e8ffa1981eafc4))

## [0.11.0](https://github.com/peetzweg/opendisplay/compare/v0.10.1...v0.11.0) (2026-07-07)


### Features

* **web:** full-bleed showcase strip with ad-blocker-proof tweet fallbacks ([26879c2](https://github.com/peetzweg/opendisplay/commit/26879c28f7c2912e8fc86b7c24ea3de7c58ac3d1))
* **web:** replace live X embeds with self-hosted static post cards ([9415b37](https://github.com/peetzweg/opendisplay/commit/9415b37ba2639ced50707b52efae921f5b2d84d2))
* **web:** showcase community tweets alongside the demo video ([9d95a94](https://github.com/peetzweg/opendisplay/commit/9d95a94cb56dcb4b99b630204610576cc4e8ec47))
* **web:** showcase community tweets alongside the demo video ([b32a4d1](https://github.com/peetzweg/opendisplay/commit/b32a4d1f2327e7d06166f4892acd6d70a70137dd))


### Bug Fixes

* **mac:** force extend-mode virtual display out of system mirror sets ([84f7dee](https://github.com/peetzweg/opendisplay/commit/84f7dee8e22f80c7b7a5d1e3bc23cb933fa56817))
* **mac:** force extend-mode virtual display out of system mirror sets ([#100](https://github.com/peetzweg/opendisplay/issues/100)) ([e3fca0e](https://github.com/peetzweg/opendisplay/commit/e3fca0e0869faafe9af9e3bd617ed9e8c936b64a))

## [0.10.1](https://github.com/peetzweg/opendisplay/compare/v0.10.0...v0.10.1) (2026-07-03)


### Bug Fixes

* **ci:** appcast never publishes on first release (untracked file) ([090144c](https://github.com/peetzweg/opendisplay/commit/090144cd195acf2397d804ddf5e5538ed7ece1ac))
* **ci:** publish appcast on first release (detect untracked file) ([db16008](https://github.com/peetzweg/opendisplay/commit/db16008ef3c9176b33ba3b8c319cc843547155c1))

## [0.10.0](https://github.com/peetzweg/opendisplay/compare/v0.9.0...v0.10.0) (2026-07-03)


### Features

* **mac:** scaffold Sparkle auto-update with Pages-hosted appcast ([42415f8](https://github.com/peetzweg/opendisplay/commit/42415f802485136b7bf4261705aae47863430787))
* **mac:** Sparkle auto-update with Pages-hosted appcast (rebase of [#70](https://github.com/peetzweg/opendisplay/issues/70)) ([1d52c29](https://github.com/peetzweg/opendisplay/commit/1d52c298cb3ed125e340fd6d9f115521a2404370))
* **web:** activate App Store download link for iOS receiver ([9ae421e](https://github.com/peetzweg/opendisplay/commit/9ae421ee079b558bb1ad095dab35a007eabb1b5b))
* **web:** add demo video section ([6a5a358](https://github.com/peetzweg/opendisplay/commit/6a5a358730e7844f528dcb9fcabf2b14a36c6e01))
* **web:** add hero app-icon logo with animated navbar handoff ([c4b2997](https://github.com/peetzweg/opendisplay/commit/c4b29971778905c1e29606a7d51f63c3d281f3e7))
* **web:** add multi-screen feature, tweak Ko-fi iPad wording ([279a39d](https://github.com/peetzweg/opendisplay/commit/279a39dd12dc58b6dbff9f78c9c8ac234fd40e37))
* **web:** add Plausible analytics and iOS Smart App Banner ([5504d91](https://github.com/peetzweg/opendisplay/commit/5504d91d46fbd6f4d41e964df5733eea9855eab5))
* **web:** add social share image and FAQPage structured data ([3fe0915](https://github.com/peetzweg/opendisplay/commit/3fe0915d25381a3f3276d61d88e4df5e463dc97c))
* **web:** align download secondary links, add older-version link, iPadOS, mobile step order ([1d59277](https://github.com/peetzweg/opendisplay/commit/1d59277bc1402f609a47d5fa184c93ee5351f34c))
* **web:** refine feature copy and reorder the grid ([a4e0799](https://github.com/peetzweg/opendisplay/commit/a4e0799a4ce6e2bb3ddd896e8113e1136f6df03f))
* **web:** reorder sections, Ko-fi branding, cost transparency, scroll-spy ([36105d3](https://github.com/peetzweg/opendisplay/commit/36105d3b1624f869ba7ce2fea29227281ceb7468))
* **web:** serve site from opendisplay.app custom domain ([712918f](https://github.com/peetzweg/opendisplay/commit/712918f21ca03c9a457a75766165896b2f7c99a2))


### Bug Fixes

* **ci:** guard Sparkle appcast step via env, not secrets context ([acd23b5](https://github.com/peetzweg/opendisplay/commit/acd23b5ca0fb087908494ada816cb3cb16ecf197))
* **ci:** release workflow fails at startup (secrets in if:) ([ff2e82f](https://github.com/peetzweg/opendisplay/commit/ff2e82f31f96973aee70674f648d56b4c47c2788))

## [0.9.0](https://github.com/peetzweg/opendisplay/compare/v0.8.0...v0.9.0) (2026-06-30)


### Features

* rename app to OpenDisplay ([07d9962](https://github.com/peetzweg/opendisplay/commit/07d9962ef83ffab8628a263f978e98d5f1cd1d94))

## [0.8.0](https://github.com/peetzweg/opensidecar/compare/v0.7.2...v0.8.0) (2026-06-29)


### Features

* **site:** improve landing-page SEO (robots, sitemap, meta) ([757983c](https://github.com/peetzweg/opensidecar/commit/757983c33d2d310dd9b32749b3cf8827d8b99eeb))
* **site:** improve landing-page SEO (robots, sitemap, meta) ([d1e63c9](https://github.com/peetzweg/opensidecar/commit/d1e63c902fcdbf462b49e1eef441087b459cab05)), closes [#59](https://github.com/peetzweg/opensidecar/issues/59)


### Bug Fixes

* **mac:** guard liveness monitors against double-start ([#75](https://github.com/peetzweg/opensidecar/issues/75) hardening) ([0c96e65](https://github.com/peetzweg/opensidecar/commit/0c96e65f75d6de1de980dc9b80fc7a57728e5da0))
* **mac:** stop CPU leak that creeps up across sleep/wake ([#75](https://github.com/peetzweg/opensidecar/issues/75)) ([c365668](https://github.com/peetzweg/opensidecar/commit/c365668e1a45e9dfbde44b1256ea9b4982270638))
* **mac:** stop cursor-image poll leak across sleep/wake ([#75](https://github.com/peetzweg/opensidecar/issues/75)) ([0e8a959](https://github.com/peetzweg/opensidecar/commit/0e8a9591cc6e2d73507c355ce84178344b0fcfae))

## [0.7.2](https://github.com/peetzweg/opensidecar/compare/v0.7.1...v0.7.2) (2026-06-23)


### Bug Fixes

* cd the DMG shell block to the repo root instead of expanding paths ([557bbf9](https://github.com/peetzweg/opensidecar/commit/557bbf9f5d7f9d75cd32b763a3c1347a843d6fa5))

## [0.7.1](https://github.com/peetzweg/opensidecar/compare/v0.7.0...v0.7.1) (2026-06-23)


### Bug Fixes

* use absolute paths when packaging the macOS DMG ([04860c7](https://github.com/peetzweg/opensidecar/commit/04860c7cf3549cbfb5b2e881cd017a3493df8c6e))

## [0.7.0](https://github.com/peetzweg/opensidecar/compare/v0.6.16...v0.7.0) (2026-06-23)


### Features

* **iOS:** first-run onboarding hint that the Mac app is required ([3d012f3](https://github.com/peetzweg/opensidecar/commit/3d012f30024f946b04064716f143bdf60762820a)), closes [#49](https://github.com/peetzweg/opensidecar/issues/49)
* new app icon + branding (laptop + display, happy-Mac faces) ([65dabce](https://github.com/peetzweg/opensidecar/commit/65dabce97541a0c470f5eadd3942e09eae664190))
* ship notarized .dmg + wire TestFlight link ([#48](https://github.com/peetzweg/opensidecar/issues/48)) ([1c10ce9](https://github.com/peetzweg/opensidecar/commit/1c10ce964a62180a4aea427ecf8965ab706b9045))
* ship notarized .dmg, wire TestFlight link ([#48](https://github.com/peetzweg/opensidecar/issues/48)) ([e902f14](https://github.com/peetzweg/opensidecar/commit/e902f14f30404f0b84600bb307591c7c6491af70))


### Bug Fixes

* **docs:** restore horizontal padding on mobile for hero and table ([7b10044](https://github.com/peetzweg/opensidecar/commit/7b100441433b94680972fd8e2473e66ddb36240e))

## [0.6.16](https://github.com/peetzweg/opensidecar/compare/v0.6.15...v0.6.16) (2026-06-15)


### Bug Fixes

* inject release version and unique build number into app builds ([924b464](https://github.com/peetzweg/opensidecar/commit/924b464f43d1170808b77e48448b6e2ecdd61ab4))

## [0.6.15](https://github.com/peetzweg/opensidecar/compare/v0.6.14...v0.6.15) (2026-06-15)


### Bug Fixes

* use full explicit iOS app icon set for TestFlight validation ([42569e3](https://github.com/peetzweg/opensidecar/commit/42569e381538eceaf8c8c070332b4939788d0338))

## [0.6.14](https://github.com/peetzweg/opensidecar/compare/v0.6.13...v0.6.14) (2026-06-15)


### Bug Fixes

* add CFBundleIcons with both IconName and IconFiles to resolve 90022/90023 ([271bd7a](https://github.com/peetzweg/opensidecar/commit/271bd7a5edf4277730dc3da4cc7f73c3f9398848))
* move legacy icons to iOS/ root, drop CFBundleIcons ([10e5b51](https://github.com/peetzweg/opensidecar/commit/10e5b51a1d313f8b43ff49efe4ed5f7e5f42ef3a))

## [0.6.13](https://github.com/peetzweg/opensidecar/compare/v0.6.12...v0.6.13) (2026-06-15)


### Bug Fixes

* add standalone legacy icon PNGs to fix altool 90022/90023/90713 ([783ecdd](https://github.com/peetzweg/opensidecar/commit/783ecddc5c214e8b385399159b935262af0fbb6f))

## [0.6.12](https://github.com/peetzweg/opensidecar/compare/v0.6.11...v0.6.12) (2026-06-15)


### Bug Fixes

* try universal/ios without size or rendering-intent ([d3fa276](https://github.com/peetzweg/opensidecar/commit/d3fa2769ee607b3c6803810aa549c769803b5778))

## [0.6.11](https://github.com/peetzweg/opensidecar/compare/v0.6.10...v0.6.11) (2026-06-15)


### Bug Fixes

* combined icon format with rendering-intent + CFBundleIconName ([9b606c1](https://github.com/peetzweg/opensidecar/commit/9b606c1646626cac1d48bd6b73344281cbb7e63f))

## [0.6.10](https://github.com/peetzweg/opensidecar/compare/v0.6.9...v0.6.10) (2026-06-15)


### Bug Fixes

* use Xcode 26 icon format with rendering-intent template ([1169c57](https://github.com/peetzweg/opensidecar/commit/1169c57c4ec1b84bae0ae73ea6bae96f00cb6358))

## [0.6.9](https://github.com/peetzweg/opensidecar/compare/v0.6.8...v0.6.9) (2026-06-15)


### Bug Fixes

* add universal ios-marketing icon alongside per-size entries ([0075d95](https://github.com/peetzweg/opensidecar/commit/0075d95ba31c8286106e106a0591fc48ecbc6dd8))

## [0.6.8](https://github.com/peetzweg/opensidecar/compare/v0.6.7...v0.6.8) (2026-06-15)


### Bug Fixes

* use Xcode 16+ universal app icon format for iOS ([fdcf118](https://github.com/peetzweg/opensidecar/commit/fdcf11894f4962d288fd54e1a6b3c16c8a551e5a))

## [0.6.7](https://github.com/peetzweg/opensidecar/compare/v0.6.6...v0.6.7) (2026-06-15)


### Bug Fixes

* add iPad icon sizes and switch CI to macos-26 for iOS 26 SDK ([2e0ad58](https://github.com/peetzweg/opensidecar/commit/2e0ad589ee80c039fb6fed7c18b286d67336e599))

## [0.6.6](https://github.com/peetzweg/opensidecar/compare/v0.6.5...v0.6.6) (2026-06-15)


### Bug Fixes

* pass explicit app_identifier to upload_to_testflight ([8bd61c4](https://github.com/peetzweg/opensidecar/commit/8bd61c4dad87333a8db276e48672f51db4d0bf64))

## [0.6.5](https://github.com/peetzweg/opensidecar/compare/v0.6.4...v0.6.5) (2026-06-15)


### Bug Fixes

* add setup_ci for keychain and correct Mac profile name ([c29944c](https://github.com/peetzweg/opensidecar/commit/c29944c3073967418801eb63c1656d441922612c))

## [0.6.4](https://github.com/peetzweg/opensidecar/compare/v0.6.3...v0.6.4) (2026-06-14)


### Bug Fixes

* wire match profiles to xcodebuild via update_code_signing_settings ([ea0fcdd](https://github.com/peetzweg/opensidecar/commit/ea0fcddad566170d892391287dc1c83d349d5b71))

## [0.6.3](https://github.com/peetzweg/opensidecar/compare/v0.6.2...v0.6.3) (2026-06-14)


### Bug Fixes

* use manual code signing for iOS Release to work with match ([200f665](https://github.com/peetzweg/opensidecar/commit/200f66571f159aff875543cbf87db3f5ffbc0752))

## [0.6.2](https://github.com/peetzweg/opensidecar/compare/v0.6.1...v0.6.2) (2026-06-14)


### Bug Fixes

* add explicit schemes to project.yml and restore SSH deploy key workflow ([9262883](https://github.com/peetzweg/opensidecar/commit/9262883fb656062054887479fa9fee7496dec1cd))

## [0.6.1](https://github.com/peetzweg/opensidecar/compare/v0.6.0...v0.6.1) (2026-06-14)


### Bug Fixes

* trigger release build with split CI jobs ([99100a6](https://github.com/peetzweg/opensidecar/commit/99100a6087d41db461bf45b674f84f60a94ddb81))

## [0.6.0](https://github.com/peetzweg/opensidecar/compare/v0.5.0...v0.6.0) (2026-06-14)


### Features

* fastlane release pipeline for iOS TestFlight and notarized Mac builds ([d940685](https://github.com/peetzweg/opensidecar/commit/d940685d9a515a0f11fe248c1f85e95e67a8d39d))

## [0.5.0](https://github.com/peetzweg/opensidecar/compare/v0.4.0...v0.5.0) (2026-06-11)


### Features

* auto-connect the -host/-port manual endpoint alongside devices ([e3dfc0f](https://github.com/peetzweg/opensidecar/commit/e3dfc0f7db6de8a1aaa39c4afedd6d2db4df9830))
* dedupe USB/WiFi sessions to the same physical device ([3228256](https://github.com/peetzweg/opensidecar/commit/3228256139ab80e658c7f0d019b30f91346ee854))
* multi-device sessions — one virtual display per connected device ([272a794](https://github.com/peetzweg/opensidecar/commit/272a794d20946dd8133cdb673104c589ed87c81b))
* multiple devices as simultaneous extended displays ([bc6b869](https://github.com/peetzweg/opensidecar/commit/bc6b869a321a964656d9c30c249c558c1afe8d99))
* one row per physical device, no automatic transport handover ([1cf5745](https://github.com/peetzweg/opensidecar/commit/1cf57450a09c632388fbb4f833f701e8aed89c54))
* per-display test patterns + multi-device docs and test tool ([d04a4ce](https://github.com/peetzweg/opensidecar/commit/d04a4cec233a061d1b6ef0d9fb12b27094b35cc5))
* relicense from MIT to GPL-3.0 ([22607a7](https://github.com/peetzweg/opensidecar/commit/22607a760afe0589f1f2485743b0a972b5f71804))


### Bug Fixes

* enforce HiDPI mode continuously, orientation-specific display serials ([300330e](https://github.com/peetzweg/opensidecar/commit/300330ea05d8ab0b99d9a3822bf745b33a2d28a7))
* real event source + clickState on injected clicks ([ede0ce4](https://github.com/peetzweg/opensidecar/commit/ede0ce4c11a0da2385109222338398216676d248))
* size the cursor sprite against the live display mode ([b494081](https://github.com/peetzweg/opensidecar/commit/b49408116d320655e2a13d0dbec5b45d220fb64a))
* user clicks take over dying sessions; recover vanished [@2x](https://github.com/2x) modes ([0b74810](https://github.com/peetzweg/opensidecar/commit/0b74810acf013116e8343bcebea422da661f262d))

## [0.4.0](https://github.com/peetzweg/opensidecar/compare/v0.3.0...v0.4.0) (2026-06-11)


### Features

* built-in USB connectivity (drop the iproxy requirement) ([3ab674a](https://github.com/peetzweg/opensidecar/commit/3ab674acc15f271dd36d3001abee927aff762c41))
* built-in USB connectivity over usbmuxd, drop the iproxy requirement ([79e07a5](https://github.com/peetzweg/opensidecar/commit/79e07a5bf011ad341a45c3f0de4fb7eac3002463))
* editable device name for the WiFi connection picker ([eb6f036](https://github.com/peetzweg/opensidecar/commit/eb6f036f062954cdd43f0159763e50431a692de1))
* editable device name for the WiFi picker ([a470abc](https://github.com/peetzweg/opensidecar/commit/a470abc74a18b84194507669b645423f76c5b6f9))


### Bug Fixes

* cursor disappears after a reconnect ([288e3b1](https://github.com/peetzweg/opensidecar/commit/288e3b10b1e0538034e39715f99a869036d6b51e))
* device-name field needed two taps to edit ([0855813](https://github.com/peetzweg/opensidecar/commit/0855813fafb457f04cec8710617c0de9ef24dc91))
* re-send the cursor sprite to a reconnecting receiver ([2c13082](https://github.com/peetzweg/opensidecar/commit/2c130820deb94cebadada633a08c934e16d5c7db))
* wrap the performance overlay so it fits in portrait ([809368c](https://github.com/peetzweg/opensidecar/commit/809368cc8bdff47e6c59a732aac8df59f9431ba5))

## [0.3.0](https://github.com/peetzweg/opensidecar/compare/v0.2.0...v0.3.0) (2026-06-10)


### Features

* app presentation modes and menu bar panel sizing fix ([cc7caa5](https://github.com/peetzweg/opensidecar/commit/cc7caa593b99c1f2cecc2eb5e5fa55ecc6fd6fbe))
* end session when the device disconnects, rename Phone target to iOS ([5b99719](https://github.com/peetzweg/opensidecar/commit/5b99719cb5a630b3bfc103aca5844d4e82513456))
* experimental Metal renderer with true glass-time latency metric ([e9b784c](https://github.com/peetzweg/opensidecar/commit/e9b784c6b444c86b6527889827db0cd111d9e7f4))
* local cursor echo — pointer rendered on-device off the video path ([f043be5](https://github.com/peetzweg/opensidecar/commit/f043be5da9263fa3e5e86ca4f8d9b3759eee8f6e))
* menu bar app, true latency telemetry, quality presets, low-latency encoder ([d826668](https://github.com/peetzweg/opensidecar/commit/d826668f189078287682148744eeb341a50e32c0))
* transport badge and expanded debug overlay, Release deployment ([547355d](https://github.com/peetzweg/opensidecar/commit/547355d51f55c7eeaa07ffce4a7e336e6159617f))


### Bug Fixes

* Metal renderer A/B verdict — system layer wins, Metal stays opt-in ([49b4b8d](https://github.com/peetzweg/opensidecar/commit/49b4b8d83d59d780fb5059575dd8c13ab7afd041))
* rebuild the capture pipeline when the stream dies ([bc0f9d8](https://github.com/peetzweg/opensidecar/commit/bc0f9d8416d1fa301ed5e6859978738af64f06bb))


### Performance Improvements

* sustain true 60fps capture and cut input latency ([964d567](https://github.com/peetzweg/opensidecar/commit/964d5678e891055ea126b2ffa10fba97ade6a283))

## [0.2.0](https://github.com/peetzweg/opensidecar/compare/v0.1.0...v0.2.0) (2026-06-10)


### Features

* Arrange Displays shortcut in the Mac app ([c64bdec](https://github.com/peetzweg/opensidecar/commit/c64bdec442499408811ff64badaaae5954e129d5))
* opt-in performance overlay on the iPhone ([770b5d1](https://github.com/peetzweg/opensidecar/commit/770b5d1609aeda27e082e01cf7c5ee1dcf0df82f))
* permission status UI, iOS settings screen, system light/dark mode ([f5a4131](https://github.com/peetzweg/opensidecar/commit/f5a41311ed8bc2cd749f6168b37d8ed5339ff7f9))
* rebrand to a neutral Apple white-and-blue palette ([d2543a0](https://github.com/peetzweg/opensidecar/commit/d2543a067afd3ae286b451b95672200d5e47b3ef))


### Bug Fixes

* automatic recovery from stale and half-open connections ([8b49ccb](https://github.com/peetzweg/opensidecar/commit/8b49ccb540ee4e335d486472d470857dd8324808))

## 0.1.0 (2026-06-10)


### Features

* automated releases with downloadable macOS and iOS builds ([377b5d3](https://github.com/peetzweg/opensidecar/commit/377b5d3621b8cf826cc7f74ff3fdc23607577d08))
