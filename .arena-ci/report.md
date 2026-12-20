# Arena CI fix report

| step | outcome |
|---|---|
| clippy default | success |
| clippy opus-rust | success |
| test default | success |
| test opus-rust | success |

<details><summary>clippy-default (last 300 lines)</summary>

```text
  Downloaded serde_core v1.0.230
  Downloaded serde_derive v1.0.230
  Downloaded socket2 v0.6.7
  Downloaded symphonia-format-isomp4 v0.6.1
  Downloaded tracing-attributes v0.1.32
  Downloaded crypto-common v0.1.7
  Downloaded percent-encoding v2.3.2
  Downloaded wayland-backend v0.3.17
  Downloaded polling v3.12.0
  Downloaded symphonia-bundle-mp3 v0.6.1
  Downloaded num-complex v0.4.6
  Downloaded pin-project-lite v0.2.19
  Downloaded uuid v1.29.3
  Downloaded wayland-client v0.31.15
  Downloaded regex-lite v0.1.9
  Downloaded serde v1.0.230
  Downloaded tracing v0.1.45
  Downloaded url v2.5.9
  Downloaded futures-io v0.3.34
  Downloaded tower v0.5.3
  Downloaded rustls-webpki v0.103.17
  Downloaded typenum v1.20.1
  Downloaded smithay-client-toolkit v0.19.2
  Downloaded bitflags v2.13.2
  Downloaded itoa v1.0.19
  Downloaded memmap2 v0.9.12
  Downloaded png v0.18.1
  Downloaded symphonia-core v0.6.1
  Downloaded reqwest v0.13.5
  Downloaded serde_json v1.0.157
  Downloaded wayland-protocols v0.32.13
  Downloaded tower-http v0.6.11
  Downloaded crc32fast v1.5.6
  Downloaded lazy_static v1.5.1
  Downloaded ttf-parser v0.25.1
  Downloaded zlib-rs v0.6.10
  Downloaded find-msvc-tools v0.1.18
  Downloaded foldhash v0.1.5
  Downloaded quick-xml v0.41.0
  Downloaded zune-jpeg v0.5.17
  Downloaded vcpkg v0.2.15
  Downloaded syn v3.0.10
  Downloaded futures-channel v0.3.34
  Downloaded syn v2.0.119
  Downloaded rustfft v6.4.1
  Downloaded rustix v0.38.44
  Downloaded rustls v0.23.49
  Downloaded rustix v1.1.6
  Downloaded zruntime v0.2.5
  Downloaded zbus v6.6.0
  Downloaded writeable v0.6.4
  Downloaded num-integer v0.1.47
  Downloaded yoke v0.8.4
  Downloaded miniz_oxide v0.8.9
  Downloaded tokio v1.54.2
  Downloaded log v0.4.35
  Downloaded pxfm v0.2.2
  Downloaded litemap v0.8.3
  Downloaded zerofrom v0.1.8
  Downloaded image-webp v0.2.5
  Downloaded ring v0.17.14
  Downloaded flate2 v1.1.11
  Downloaded wayland-scanner v0.31.11
  Downloaded zcheapstr v1.4.0
  Downloaded getrandom v0.2.17
  Downloaded base64 v0.23.1
  Downloaded bytes v1.12.2
  Downloaded miniz_oxide v0.9.1
  Downloaded memchr v2.8.4
  Downloaded zbus_utils v6.2.0
  Downloaded icu_locale_core v2.4.0
  Downloaded http v1.6.0
  Downloaded hyper-util v0.1.22
  Downloaded icu_provider v2.4.0
  Downloaded icu_collections v2.4.0
  Downloaded xkbcommon v0.7.0
  Downloaded zbus_macros v6.6.0
  Downloaded openssl-sys v0.9.118
  Downloaded fontdue v0.9.5
  Downloaded cpal v0.15.3
  Downloaded mio v1.2.6
  Downloaded icu_properties v2.4.0
  Downloaded xkeysym v0.2.1
  Downloaded idna v1.1.0
  Downloaded libm v0.2.16
  Downloaded futures-util v0.3.34
  Downloaded hyper v1.13.1
  Downloaded icu_properties_data v2.4.0
  Downloaded moxcms v0.8.2
  Downloaded winnow v1.0.5
  Downloaded openssl v0.10.82
  Downloaded image v0.25.10
  Downloaded icu_normalizer v2.4.0
  Downloaded libc v0.2.191
  Downloaded linux-raw-sys v0.4.15
  Downloaded linux-raw-sys v0.12.1
  Downloaded opusic-sys v0.7.9
   Compiling proc-macro2 v1.0.107
   Compiling quote v1.0.47
   Compiling unicode-ident v1.0.27
    Checking bitflags v2.13.2
    Checking smallvec v1.16.6
   Compiling libc v0.2.191
   Compiling autocfg v1.5.2
   Compiling shlex v2.0.1
   Compiling find-msvc-tools v0.1.18
   Compiling cc v1.14.0
   Compiling num-traits v0.2.19
   Compiling pkg-config v0.3.34
    Checking log v0.4.35
    Checking cfg-if v1.0.5
    Checking strength_reduce v0.2.4
    Checking lazy_static v1.5.1
    Checking stable_deref_trait v1.2.1
    Checking pin-project-lite v0.2.19
    Checking futures-core v0.3.34
   Compiling serde_core v1.0.230
    Checking num-integer v0.1.47
    Checking primal-check v0.3.4
    Checking transpose v0.2.3
    Checking num-complex v0.4.6
   Compiling rustix v1.1.6
   Compiling syn v3.0.10
    Checking linux-raw-sys v0.12.1
    Checking rustfft v6.4.1
    Checking bytes v1.12.2
    Checking regex-lite v0.1.9
   Compiling wayland-sys v0.31.11
    Checking socket2 v0.6.7
   Compiling ring v0.17.14
   Compiling wayland-backend v0.3.17
    Checking itoa v1.0.19
    Checking litemap v0.8.3
    Checking writeable v0.6.4
    Checking slab v0.4.12
    Checking utf_types v1.0.0
   Compiling serde v1.0.230
    Checking utf8_iter v1.1.0
   Compiling synstructure v0.14.0
   Compiling bytemuck_derive v1.12.1
   Compiling zerofrom-derive v0.1.8
   Compiling yoke-derive v0.8.4
    Checking zerofrom v0.1.8
    Checking bytemuck v1.25.2
   Compiling zerovec-derive v0.11.7
    Checking yoke v0.8.4
   Compiling displaydoc v0.2.7
    Checking symphonia-core v0.6.1
    Checking zerotrie v0.2.5
   Compiling serde_derive v1.0.230
    Checking zerovec v0.11.9
    Checking tinystr v0.8.5
    Checking icu_locale_core v2.4.0
    Checking symphonia-metadata v0.6.1
    Checking symphonia-common v0.6.1
    Checking potential_utf v0.1.6
    Checking mio v1.2.6
    Checking downcast-rs v1.2.1
   Compiling icu_properties_data v2.4.0
    Checking zeroize v1.9.2
    Checking futures-io v0.3.34
   Compiling icu_normalizer_data v2.4.0
   Compiling memchr v2.8.4
    Checking rustls-pki-types v1.16.0
    Checking tokio v1.54.2
   Compiling quick-xml v0.41.0
    Checking icu_provider v2.4.0
    Checking icu_collections v2.4.0
    Checking http v1.6.0
    Checking getrandom v0.2.17
    Checking untrusted v0.9.0
   Compiling wayland-client v0.31.15
    Checking futures-sink v0.3.34
   Compiling version_check v0.9.5
   Compiling generic-array v0.14.7
    Checking http-body v1.1.0
   Compiling wayland-scanner v0.31.11
   Compiling tracing-attributes v0.1.32
    Checking simd-adler32 v0.3.10
   Compiling rustls v0.23.49
    Checking tracing-core v0.1.37
   Compiling httparse v1.10.1
    Checking percent-encoding v2.3.2
    Checking futures-task v0.3.34
    Checking tracing v0.1.45
    Checking futures-util v0.3.34
    Checking icu_normalizer v2.4.0
    Checking icu_properties v2.4.0
   Compiling syn v2.0.119
    Checking sync_wrapper v1.0.3
    Checking subtle v2.6.1
   Compiling libm v0.2.16
    Checking typenum v1.20.1
    Checking adler2 v2.0.1
   Compiling rustix v0.38.44
    Checking try-lock v0.2.5
   Compiling crc32fast v1.5.6
    Checking tower-service v0.3.3
    Checking once_cell v1.21.4
   Compiling thiserror v1.0.69
   Compiling thiserror-impl v1.0.69
    Checking want v0.3.2
    Checking idna_adapter v1.2.2
   Compiling alsa-sys v0.3.1
   Compiling cmake v0.1.58
   Compiling zmij v1.0.23
    Checking linux-raw-sys v0.4.15
    Checking atomic-waker v1.1.2
    Checking hyper v1.13.1
   Compiling opusic-sys v0.7.9
    Checking idna v1.1.0
    Checking miniz_oxide v0.9.1
    Checking form_urlencoded v1.2.3
    Checking futures-channel v0.3.34
    Checking polling v3.12.0
   Compiling winnow v1.0.5
    Checking ipnet v2.12.3
   Compiling serde_json v1.0.157
    Checking openssl-probe v0.2.2
    Checking base64 v0.23.1
    Checking tower-layer v0.3.3
    Checking tower v0.5.3
    Checking hyper-util v0.1.22
    Checking rustls-native-certs v0.8.5
    Checking calloop v0.13.0
   Compiling zbus_utils v6.2.0
    Checking flate2 v1.1.11
    Checking core_maths v0.1.1
    Checking url v2.5.9
    Checking rustls-webpki v0.103.17
    Checking crypto-common v0.1.7
    Checking block-buffer v0.10.4
    Checking miniz_oxide v0.8.9
    Checking wayland-protocols v0.32.13
    Checking fdeflate v0.3.7
    Checking xkeysym v0.2.1
    Checking memmap2 v0.8.0
    Checking zocket v0.2.1
   Compiling smithay-client-toolkit v0.19.2
    Checking pxfm v0.2.2
    Checking tokio-rustls v0.26.6
    Checking quick-error v2.0.1
    Checking allocator-api2 v0.2.22
    Checking extended v0.1.0
    Checking equivalent v1.0.3
    Checking xcursor v0.3.12
    Checking byteorder-lite v0.1.0
    Checking cursor-icon v1.2.0
   Compiling cpal v0.15.3
    Checking foldhash v0.1.5
    Checking zune-core v0.5.5
    Checking zune-jpeg v0.5.17
    Checking hashbrown v0.15.5
    Checking wayland-csd-frame v0.3.0
    Checking wayland-protocols-wlr v0.3.12
    Checking image-webp v0.2.5
    Checking wayland-cursor v0.31.14
    Checking symphonia-format-riff v0.6.1
    Checking moxcms v0.8.2
    Checking hyper-rustls v0.27.11
    Checking rustls-platform-verifier v0.7.1
    Checking zruntime v0.2.5
    Checking xkbcommon v0.7.0
    Checking png v0.18.1
    Checking digest v0.10.7
   Compiling zbus_macros v6.6.0
    Checking tower-http v0.6.11
    Checking alsa v0.9.1
    Checking ttf-parser v0.25.1
    Checking calloop-wayland-source v0.3.0
    Checking zcheapstr v1.4.0
    Checking http-body-util v0.1.5
    Checking uuid v1.29.3
    Checking symphonia-codec-aac v0.6.1
    Checking symphonia-bundle-flac v0.6.1
    Checking symphonia-format-ogg v0.6.1
    Checking symphonia-format-mkv v0.6.1
    Checking symphonia-format-isomp4 v0.6.1
    Checking symphonia-codec-vorbis v0.6.1
    Checking symphonia-codec-alac v0.6.1
    Checking symphonia-codec-pcm v0.6.1
    Checking symphonia-bundle-mp3 v0.6.1
    Checking symphonia-codec-adpcm v0.6.1
   Compiling serde_repr v0.1.21
   Compiling async-trait v0.1.92
    Checking memmap2 v0.9.12
    Checking ordered-stream v0.2.0
    Checking cpufeatures v0.2.17
    Checking endi v1.1.1
    Checking dasp_sample v0.11.0
    Checking hex v0.4.3
    Checking sha2 v0.10.9
    Checking zbus v6.6.0
    Checking symphonia v0.6.1
    Checking fontdue v0.9.5
    Checking reqwest v0.13.5
    Checking image v0.25.10
    Checking symphonia-adapter-libopus v0.3.0
    Checking bitbar v0.1.12 (/home/runner/work/BitBar/BitBar)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 38.19s
```
</details>

<details><summary>clippy-opus (last 300 lines)</summary>

```text
 Downloading crates ...
  Downloaded symphonia-opus v0.1.3
    Checking symphonia-opus v0.1.3
    Checking bitbar v0.1.12 (/home/runner/work/BitBar/BitBar)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 2.87s
```
</details>

<details><summary>test-default (last 300 lines)</summary>

```text
   Compiling potential_utf v0.1.6
   Compiling zerotrie v0.2.5
   Compiling mio v1.2.6
   Compiling symphonia-core v0.6.1
   Compiling zeroize v1.9.2
   Compiling futures-io v0.3.34
   Compiling downcast-rs v1.2.1
   Compiling rustls-pki-types v1.16.0
   Compiling icu_provider v2.4.0
   Compiling tokio v1.54.2
   Compiling icu_collections v2.4.0
   Compiling wayland-backend v0.3.17
   Compiling symphonia-metadata v0.6.1
   Compiling http v1.6.0
   Compiling symphonia-common v0.6.1
   Compiling quick-xml v0.41.0
   Compiling getrandom v0.2.17
   Compiling untrusted v0.9.0
   Compiling futures-sink v0.3.34
   Compiling ring v0.17.14
   Compiling wayland-scanner v0.31.11
   Compiling serde v1.0.230
   Compiling http-body v1.1.0
   Compiling icu_normalizer_data v2.4.0
   Compiling icu_properties_data v2.4.0
   Compiling percent-encoding v2.3.2
   Compiling tracing-core v0.1.37
   Compiling futures-task v0.3.34
   Compiling simd-adler32 v0.3.10
   Compiling futures-util v0.3.34
   Compiling icu_properties v2.4.0
   Compiling tracing v0.1.45
   Compiling icu_normalizer v2.4.0
   Compiling wayland-client v0.31.15
   Compiling rustls-webpki v0.103.17
   Compiling sync_wrapper v1.0.3
   Compiling adler2 v2.0.1
   Compiling try-lock v0.2.5
   Compiling tower-service v0.3.3
   Compiling once_cell v1.21.4
   Compiling subtle v2.6.1
   Compiling typenum v1.20.1
   Compiling rustls v0.23.49
   Compiling want v0.3.2
   Compiling idna_adapter v1.2.2
   Compiling httparse v1.10.1
   Compiling atomic-waker v1.1.2
   Compiling generic-array v0.14.7
   Compiling linux-raw-sys v0.4.15
   Compiling winnow v1.0.5
   Compiling rustix v0.38.44
   Compiling hyper v1.13.1
   Compiling idna v1.1.0
   Compiling thiserror v1.0.69
   Compiling crc32fast v1.5.6
   Compiling libm v0.2.16
   Compiling miniz_oxide v0.9.1
   Compiling form_urlencoded v1.2.3
   Compiling futures-channel v0.3.34
   Compiling polling v3.12.0
   Compiling ipnet v2.12.3
   Compiling base64 v0.23.1
   Compiling openssl-probe v0.2.2
   Compiling tower-layer v0.3.3
   Compiling rustls-native-certs v0.8.5
   Compiling hyper-util v0.1.22
   Compiling tower v0.5.3
   Compiling calloop v0.13.0
   Compiling core_maths v0.1.1
   Compiling url v2.5.9
   Compiling flate2 v1.1.11
   Compiling tokio-rustls v0.26.6
   Compiling alsa-sys v0.3.1
   Compiling zbus_utils v6.2.0
   Compiling zmij v1.0.23
   Compiling block-buffer v0.10.4
   Compiling crypto-common v0.1.7
   Compiling miniz_oxide v0.8.9
   Compiling wayland-protocols v0.32.13
   Compiling fdeflate v0.3.7
   Compiling zocket v0.2.1
   Compiling memmap2 v0.8.0
   Compiling xkeysym v0.2.1
   Compiling extended v0.1.0
   Compiling foldhash v0.1.5
   Compiling byteorder-lite v0.1.0
   Compiling cursor-icon v1.2.0
   Compiling zune-core v0.5.5
   Compiling allocator-api2 v0.2.22
   Compiling xcursor v0.3.12
   Compiling pxfm v0.2.2
   Compiling equivalent v1.0.3
   Compiling quick-error v2.0.1
   Compiling image-webp v0.2.5
   Compiling hashbrown v0.15.5
   Compiling wayland-cursor v0.31.14
   Compiling xkbcommon v0.7.0
   Compiling zune-jpeg v0.5.17
   Compiling moxcms v0.8.2
   Compiling wayland-csd-frame v0.3.0
   Compiling symphonia-format-riff v0.6.1
   Compiling zruntime v0.2.5
   Compiling wayland-protocols-wlr v0.3.12
   Compiling png v0.18.1
   Compiling zbus_macros v6.6.0
   Compiling digest v0.10.7
   Compiling serde_json v1.0.157
   Compiling alsa v0.9.1
   Compiling hyper-rustls v0.27.11
   Compiling opusic-sys v0.7.9
   Compiling tower-http v0.6.11
   Compiling calloop-wayland-source v0.3.0
   Compiling ttf-parser v0.25.1
   Compiling rustls-platform-verifier v0.7.1
   Compiling zcheapstr v1.4.0
   Compiling http-body-util v0.1.5
   Compiling symphonia-format-ogg v0.6.1
   Compiling symphonia-format-mkv v0.6.1
   Compiling symphonia-format-isomp4 v0.6.1
   Compiling symphonia-bundle-flac v0.6.1
   Compiling symphonia-codec-vorbis v0.6.1
   Compiling symphonia-codec-alac v0.6.1
   Compiling symphonia-codec-aac v0.6.1
   Compiling symphonia-codec-adpcm v0.6.1
   Compiling symphonia-bundle-mp3 v0.6.1
   Compiling symphonia-codec-pcm v0.6.1
   Compiling uuid v1.29.3
   Compiling ordered-stream v0.2.0
   Compiling memmap2 v0.9.12
   Compiling hex v0.4.3
   Compiling endi v1.1.1
   Compiling cpufeatures v0.2.17
   Compiling dasp_sample v0.11.0
   Compiling sha2 v0.10.9
   Compiling zbus v6.6.0
   Compiling cpal v0.15.3
   Compiling smithay-client-toolkit v0.19.2
   Compiling symphonia v0.6.1
   Compiling fontdue v0.9.5
   Compiling reqwest v0.13.5
   Compiling symphonia-adapter-libopus v0.3.0
   Compiling image v0.25.10
   Compiling bitbar v0.1.12 (/home/runner/work/BitBar/BitBar)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 37.63s
     Running unittests src/main.rs (target/debug/build/bitbar/40b25b04ad887dec/out/bitbar-40b25b04ad887dec)

running 97 tests
test account_library::tests::accepts_metadata_only_terminal_continuation ... ok
test account_library::tests::continuation_loops_are_bounded_and_marked_partial ... ok
test account_library::tests::discovers_secondary_and_brand_identities_but_not_disabled_accounts ... ok
test account_library::tests::authorization_is_origin_bound_and_redacted ... ok
test account_library::tests::distinguishes_empty_library_from_an_unexpected_response ... ok
test addon::tests::close_match_rejects_unrequested_remix_or_slowed_variants ... ok
test account_library::tests::playlist_tracks_keep_order_and_skip_unplayable_rows ... ok
test account_library::tests::library_includes_owned_private_titles_and_follows_grid_continuation ... ok
test addon::tests::display_mask_only_shows_addon_host ... ok
test addon::tests::match_requires_title_artist_and_close_duration ... ok
test addon::tests::manifest_builder_keeps_unknown_fields_and_private_token_out_of_summary ... ok
test auth::tests::cookie_validation_rejects_bad_input_without_echoing_it ... ok
test bar::tests::idle_or_queued_status_is_silent ... ok
test bar::tests::json_output_carries_waybar_fields_and_bounded_tooltip ... ok
test bar::tests::pango_markup_is_escaped_and_keeps_the_progress_bar ... ok
test bar::tests::plain_text_supports_any_bar_and_icon_styles ... ok
test bar::tests::progress_is_omitted_without_a_known_duration ... ok
test cipher::tests::extracts_classic_cipher_ops_and_deciphers_format_url ... ok
test cipher::tests::extracts_string_table_cipher_ops_without_c_engine ... ok
test cipher::tests::unsupported_player_vm_fails_cleanly_for_ytdlp_fallback ... ok
test cli::tests::help_documents_the_phase_one_commands ... ok
test daemon::tests::append_similar_tracks_deduplicates_queue_and_recent_history ... ok
test daemon::tests::bad_json_request_gets_safe_error_response ... ok
test daemon::tests::decode_panic_recovery_advances_to_next_track ... ok
test daemon::tests::follow_stream_emits_initial_and_wakes_on_state_change ... ok
test daemon::tests::mini_queue_rows_and_repeat_share_the_same_indices ... ok
test daemon::tests::natural_end_advances_wraps_and_preserves_position_on_failure ... ok
test daemon::tests::repeat_wraps_next_and_previous_queue_indices ... ok
test daemon::tests::shuffle_and_repeat_commands_toggle_status_flags ... ok
test daemon::tests::shuffle_keeps_the_current_track_and_toggles_status ... ok
test daemon::tests::status_includes_the_upcoming_track_for_the_mini_player ... ok
test eq::tests::band_above_nyquist_is_safely_ignored ... ok
test eq::tests::bass_preset_boosts_low_band_more_than_high_band ... ok
test eq::tests::flat_preset_passes_samples_through_unchanged ... ok
test eq::tests::large_boost_and_noise_stay_clamped_and_finite ... ok
test mpris::imp::tests::loop_status_maps_between_mpris_and_daemon_repeat ... ok
test mpris::imp::tests::mpris_metadata_contains_public_track_data_only ... ok
test mpris::imp::tests::mpris_reflects_and_controls_daemon_shuffle_and_repeat ... ok
test mpris::imp::tests::mpris_track_paths_do_not_alias_dash_and_underscore_ids ... ok
test mpv::tests::mpv_null_output_distinguishes_file_loaded_eof_and_load_failure ... ok
test native_audio::tests::bench_decode_opus_env ... ignored, CPU benchmark requiring BITBAR_BENCH_FILE path
test native_audio::tests::decode_worker_catches_panic_drops_stream_and_marks_finished ... ok
test native_audio::tests::native_eq_boosts_samples_and_keeps_output_bounded ... ok
test native_audio::tests::resampler_matches_device_rate_and_duplicates_mono_to_stereo ... ok
test native_audio::tests::spsc_ring_handles_underrun_overrun_and_wraparound ... ok
test addon::tests::configured_addon_can_supply_a_matching_lossless_stream ... ok
test native_audio::tests::symphonia_decodes_a_local_pcm_wav ... ok
test native_audio::tests::symphonia_decodes_aac_m4a_fixture ... ok
test native_audio::tests::symphonia_decodes_opus_webm_fixture ... ok
test native_popup::tests::bar_anchored_mini_margins_clamp_within_screen ... ok
test palette::tests::addon_prompt_never_displays_the_link_or_its_token ... ok
test palette::tests::manual_import_command_wins_over_similarly_named_browser_rows ... ok
test palette::tests::slash_filter_selects_a_nested_action ... ok
test palette::tests::volume_prompt_checks_range ... ok
test playlist::tests::add_track_appends_creates_and_deduplicates ... ok
test playlist::tests::malformed_playlist_file_is_ignored ... ok
test playlist::tests::playlist_names_are_validated ... ok
test native_audio::tests::staged_initial_paused_handle_does_not_interrupt_active_warm_source ... ok
test popup::tests::popup_fallback_includes_duration_for_a_single ... ok
test popup::tests::popup_formats_track_with_album_and_sanitizes_controls ... ok
test playlist::tests::playlist_round_trip_never_writes_stream_secrets ... ok
test auth::tests::fallback_file_is_private_and_round_trips ... ok
test addon::tests::addon_management_preserves_entries_and_writes_private_file ... ok
test scrobble::tests::resonance_payloads_and_thresholds_follow_spec ... ok
test scrobble::tests::url_username_and_connect_input_are_validated ... ok
test search::tests::parses_duration ... ok
test search::tests::parses_radio_panel_track_and_strips_noise ... ok
test search::tests::parses_song_metadata_and_thumbnail ... ok
test search::tests::rejects_empty_query_before_network ... ok
test settings::tests::defaults_are_valid_and_flat ... ok
test settings::tests::presets_and_custom_bands_stay_within_safe_range ... ok
test settings::tests::quality_and_theme_cycle_and_reject_unknown_values ... ok
test stream::tests::decipher_fallback_resolves_signature_cipher_when_ready_url_absent ... ok
test stream::tests::fallback_order_tries_ready_then_cipher_then_ytdlp_then_mpv ... ok
test stream::tests::live_search_resolves_audio_url ... ignored, hits live YouTube Music search and player endpoints
test stream::tests::quality_mode_selects_high_or_low_bitrate ... ok
test stream::tests::selects_ranked_direct_audio_url_and_ignores_cipher_without_decoder ... ok
test stream::tests::stream_filenames_do_not_include_paths_or_query_text ... ok
test stream::tests::unauthenticated_native_resolver_uses_visitor_data_without_cookie ... ok
test stream::tests::url_cache_parses_expire_caps_ttl_and_evicts_lru ... ok
test stream_source::tests::live_symphonia_streams_and_seeks_dash_m4a_and_webm ... ignored, hits live YouTube Music player & CDN endpoints
test scrobble::tests::verify_api_key_uses_profile_and_handles_auth_outcomes ... ok
test settings::tests::settings_persist_in_a_private_file_and_bad_values_are_reset ... ok
test scrobble::tests::private_config_redacts_secret_and_posts_to_local_mock_resonance ... ok
test stream_source::tests::streaming_source_retries_transient_503_chunk ... ok
test stream_source::tests::streaming_prefetch_stops_at_initial_cap_and_resumes_on_demand ... ok
test stream_source::tests::streaming_source_blocks_until_bytes_arrive_and_handles_200_eof ... ok
test track::tests::direct_stream_url_is_never_serialized ... ok
test ui::tests::fully_rounded_stroke_draws_a_ring_without_filling_its_center ... ok
test ui::tests::grayscale_art_uses_the_warm_neutral_fallback ... ok
test timing::tests::play_timing_records_monotonic_milestones_once_without_urls ... ok
test ui::tests::saturated_art_produces_a_readable_cover_accent ... ok
test updater::tests::extracts_tag_from_redirect_and_sha256_entries ... ok
test updater::tests::semver_parsing_and_comparison_ignore_v_prefix_and_bad_tags ... ok
test stream_source::tests::streaming_source_decodes_local_m4a_and_webm_via_http ... ok
test updater::tests::local_http_self_update_verifies_sha256_and_replaces_target ... ok
test stream_source::tests::streaming_source_supports_range_read_blocking_free_cached_seek_and_far_range_seek ... ok

test result: ok. 94 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.27s

     Running tests/cli.rs (target/debug/build/bitbar/47add76ab7694f9e/out/cli-47add76ab7694f9e)

running 15 tests
test bar_follow_streams_json_updates_and_does_not_start_daemon ... ok
test bar_is_silent_when_idle_and_does_not_start_a_daemon ... ok
test account_playlists_require_a_signing_cookie_and_leave_local_playlists_available ... ok
test bar_renders_plain_pango_and_json_for_any_bar ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating stringsALSA lib confmisc.c:855:(parse_card) 
[error.core] ALSA lib conf.c:5211:(_snd_config_evaluate) cannot find card '0'[error.core] 
function snd_func_concat returned error: No such file or directory
ALSA lib conf.c:5211:(_snd_config_evaluate) ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] [error.core] function snd_func_card_inum returned error: No such file or directoryerror evaluating name

ALSA lib confmisc.c:422:(snd_func_concat) ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] [error.core] error evaluating stringsfunction snd_func_refer returned error: No such file or directory

ALSA lib conf.c:5211:(_snd_config_evaluate) ALSA lib conf.c:5734:(snd_config_expand) [error.core] [error.core] function snd_func_concat returned error: No such file or directoryEvaluate error: No such file or directory

ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating nameALSA lib pcm.c:2722:(snd_pcm_open_noupdate) 
[error.pcm] ALSA lib conf.c:5211:(_snd_config_evaluate) Unknown PCM default[error.core] 
function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test all_settings_and_queue_features_persist_and_round_trip ... ok
test daemon_status_identifies_an_unrelated_old_binary_and_restart_does_not_signal_it ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test doctor_does_not_start_a_daemon_or_require_desktop_features ... ok
test daemon_saves_settings_and_an_idle_queue_without_starting_playback ... ok
test explicit_clipboard_import_rejects_unrelated_text_and_saves_cookie_without_echoing_it ... ok
test login_detects_browsers_without_running_them_and_opens_only_when_selected ... ok
test login_fallback_is_private_redacted_and_removed_on_logout ... ok
test logout_reports_keyring_failure_without_printing_diagnostics ... ok
test logout_finishes_without_waiting_for_the_daemon_reply ... ok
test browser_import_is_explicit_private_and_keeps_prior_login_on_failure ... ok
test daemon_restart_checks_the_build_and_never_discards_a_queue ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.61s

```
</details>

<details><summary>test-opus (last 300 lines)</summary>

```text
   Compiling symphonia-opus v0.1.3
   Compiling bitbar v0.1.12 (/home/runner/work/BitBar/BitBar)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 7.34s
     Running unittests src/main.rs (target/debug/build/bitbar/54d9403169bf5902/out/bitbar-54d9403169bf5902)

running 97 tests
test account_library::tests::accepts_metadata_only_terminal_continuation ... ok
test account_library::tests::continuation_loops_are_bounded_and_marked_partial ... ok
test account_library::tests::discovers_secondary_and_brand_identities_but_not_disabled_accounts ... ok
test account_library::tests::authorization_is_origin_bound_and_redacted ... ok
test account_library::tests::distinguishes_empty_library_from_an_unexpected_response ... ok
test addon::tests::close_match_rejects_unrequested_remix_or_slowed_variants ... ok
test account_library::tests::playlist_tracks_keep_order_and_skip_unplayable_rows ... ok
test account_library::tests::library_includes_owned_private_titles_and_follows_grid_continuation ... ok
test addon::tests::display_mask_only_shows_addon_host ... ok
test addon::tests::manifest_builder_keeps_unknown_fields_and_private_token_out_of_summary ... ok
test addon::tests::match_requires_title_artist_and_close_duration ... ok
test auth::tests::cookie_validation_rejects_bad_input_without_echoing_it ... ok
test bar::tests::idle_or_queued_status_is_silent ... ok
test bar::tests::json_output_carries_waybar_fields_and_bounded_tooltip ... ok
test bar::tests::pango_markup_is_escaped_and_keeps_the_progress_bar ... ok
test bar::tests::plain_text_supports_any_bar_and_icon_styles ... ok
test bar::tests::progress_is_omitted_without_a_known_duration ... ok
test cipher::tests::extracts_classic_cipher_ops_and_deciphers_format_url ... ok
test cipher::tests::extracts_string_table_cipher_ops_without_c_engine ... ok
test cipher::tests::unsupported_player_vm_fails_cleanly_for_ytdlp_fallback ... ok
test cli::tests::help_documents_the_phase_one_commands ... ok
test daemon::tests::append_similar_tracks_deduplicates_queue_and_recent_history ... ok
test daemon::tests::bad_json_request_gets_safe_error_response ... ok
test daemon::tests::decode_panic_recovery_advances_to_next_track ... ok
test daemon::tests::follow_stream_emits_initial_and_wakes_on_state_change ... ok
test daemon::tests::mini_queue_rows_and_repeat_share_the_same_indices ... ok
test daemon::tests::natural_end_advances_wraps_and_preserves_position_on_failure ... ok
test daemon::tests::repeat_wraps_next_and_previous_queue_indices ... ok
test daemon::tests::shuffle_and_repeat_commands_toggle_status_flags ... ok
test daemon::tests::shuffle_keeps_the_current_track_and_toggles_status ... ok
test daemon::tests::status_includes_the_upcoming_track_for_the_mini_player ... ok
test eq::tests::band_above_nyquist_is_safely_ignored ... ok
test auth::tests::fallback_file_is_private_and_round_trips ... ok
test addon::tests::addon_management_preserves_entries_and_writes_private_file ... ok
test eq::tests::flat_preset_passes_samples_through_unchanged ... ok
test mpris::imp::tests::loop_status_maps_between_mpris_and_daemon_repeat ... ok
test mpris::imp::tests::mpris_metadata_contains_public_track_data_only ... ok
test mpris::imp::tests::mpris_reflects_and_controls_daemon_shuffle_and_repeat ... ok
test mpris::imp::tests::mpris_track_paths_do_not_alias_dash_and_underscore_ids ... ok
test mpv::tests::mpv_null_output_distinguishes_file_loaded_eof_and_load_failure ... ok
test native_audio::tests::bench_decode_opus_env ... ignored, CPU benchmark requiring BITBAR_BENCH_FILE path
test native_audio::tests::decode_worker_catches_panic_drops_stream_and_marks_finished ... ok
test native_audio::tests::native_eq_boosts_samples_and_keeps_output_bounded ... ok
test native_audio::tests::resampler_matches_device_rate_and_duplicates_mono_to_stereo ... ok
test eq::tests::bass_preset_boosts_low_band_more_than_high_band ... ok
test eq::tests::large_boost_and_noise_stay_clamped_and_finite ... ok
test native_audio::tests::spsc_ring_handles_underrun_overrun_and_wraparound ... ok
test native_audio::tests::symphonia_decodes_a_local_pcm_wav ... ok
test native_audio::tests::symphonia_decodes_aac_m4a_fixture ... ok
test native_popup::tests::bar_anchored_mini_margins_clamp_within_screen ... ok
test palette::tests::addon_prompt_never_displays_the_link_or_its_token ... ok
test palette::tests::manual_import_command_wins_over_similarly_named_browser_rows ... ok
test palette::tests::slash_filter_selects_a_nested_action ... ok
test palette::tests::volume_prompt_checks_range ... ok
test playlist::tests::add_track_appends_creates_and_deduplicates ... ok
test playlist::tests::malformed_playlist_file_is_ignored ... ok
test playlist::tests::playlist_names_are_validated ... ok
test playlist::tests::playlist_round_trip_never_writes_stream_secrets ... ok
test popup::tests::popup_fallback_includes_duration_for_a_single ... ok
test popup::tests::popup_formats_track_with_album_and_sanitizes_controls ... ok
test addon::tests::configured_addon_can_supply_a_matching_lossless_stream ... ok
test native_audio::tests::symphonia_decodes_opus_webm_fixture ... ok
test scrobble::tests::resonance_payloads_and_thresholds_follow_spec ... ok
test scrobble::tests::url_username_and_connect_input_are_validated ... ok
test search::tests::parses_duration ... ok
test search::tests::parses_radio_panel_track_and_strips_noise ... ok
test search::tests::parses_song_metadata_and_thumbnail ... ok
test search::tests::rejects_empty_query_before_network ... ok
test settings::tests::defaults_are_valid_and_flat ... ok
test settings::tests::presets_and_custom_bands_stay_within_safe_range ... ok
test settings::tests::quality_and_theme_cycle_and_reject_unknown_values ... ok
test settings::tests::settings_persist_in_a_private_file_and_bad_values_are_reset ... ok
test stream::tests::decipher_fallback_resolves_signature_cipher_when_ready_url_absent ... ok
test stream::tests::fallback_order_tries_ready_then_cipher_then_ytdlp_then_mpv ... ok
test stream::tests::live_search_resolves_audio_url ... ignored, hits live YouTube Music search and player endpoints
test stream::tests::quality_mode_selects_high_or_low_bitrate ... ok
test stream::tests::selects_ranked_direct_audio_url_and_ignores_cipher_without_decoder ... ok
test stream::tests::stream_filenames_do_not_include_paths_or_query_text ... ok
test stream::tests::unauthenticated_native_resolver_uses_visitor_data_without_cookie ... ok
test stream::tests::url_cache_parses_expire_caps_ttl_and_evicts_lru ... ok
test stream_source::tests::live_symphonia_streams_and_seeks_dash_m4a_and_webm ... ignored, hits live YouTube Music player & CDN endpoints
test native_audio::tests::staged_initial_paused_handle_does_not_interrupt_active_warm_source ... ok
test scrobble::tests::private_config_redacts_secret_and_posts_to_local_mock_resonance ... ok
test scrobble::tests::verify_api_key_uses_profile_and_handles_auth_outcomes ... ok
test stream_source::tests::streaming_source_retries_transient_503_chunk ... ok
test stream_source::tests::streaming_source_decodes_local_m4a_and_webm_via_http ... ok
test timing::tests::play_timing_records_monotonic_milestones_once_without_urls ... ok
test track::tests::direct_stream_url_is_never_serialized ... ok
test ui::tests::fully_rounded_stroke_draws_a_ring_without_filling_its_center ... ok
test ui::tests::grayscale_art_uses_the_warm_neutral_fallback ... ok
test ui::tests::saturated_art_produces_a_readable_cover_accent ... ok
test updater::tests::extracts_tag_from_redirect_and_sha256_entries ... ok
test stream_source::tests::streaming_source_blocks_until_bytes_arrive_and_handles_200_eof ... ok
test updater::tests::semver_parsing_and_comparison_ignore_v_prefix_and_bad_tags ... ok
test stream_source::tests::streaming_prefetch_stops_at_initial_cap_and_resumes_on_demand ... ok
test stream_source::tests::streaming_source_supports_range_read_blocking_free_cached_seek_and_far_range_seek ... ok
test updater::tests::local_http_self_update_verifies_sha256_and_replaces_target ... ok

test result: ok. 94 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.10s

     Running tests/cli.rs (target/debug/build/bitbar/16ff5da1bc07a2af/out/cli-16ff5da1bc07a2af)

running 15 tests
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test bar_follow_streams_json_updates_and_does_not_start_daemon ... ok
test bar_is_silent_when_idle_and_does_not_start_a_daemon ... ok
test account_playlists_require_a_signing_cookie_and_leave_local_playlists_available ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test bar_renders_plain_pango_and_json_for_any_bar ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test all_settings_and_queue_features_persist_and_round_trip ... ok
test daemon_status_identifies_an_unrelated_old_binary_and_restart_does_not_signal_it ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test doctor_does_not_start_a_daemon_or_require_desktop_features ... ok
test daemon_saves_settings_and_an_idle_queue_without_starting_playback ... ok
test explicit_clipboard_import_rejects_unrelated_text_and_saves_cookie_without_echoing_it ... ok
test login_detects_browsers_without_running_them_and_opens_only_when_selected ... ok
test logout_finishes_without_waiting_for_the_daemon_reply ... ok
test logout_reports_keyring_failure_without_printing_diagnostics ... ok
test login_fallback_is_private_redacted_and_removed_on_logout ... ok
test browser_import_is_explicit_private_and_keeps_prior_login_on_failure ... ok
test daemon_restart_checks_the_build_and_never_discards_a_queue ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.61s

```
</details>
