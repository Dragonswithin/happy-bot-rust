# Historical Stage 1 contract reference

The clean-checkout oracle replies are frozen in `tests/reference/python.json` and `python-kde.json`. Happy Bot KDE has been retired, so they are no longer regenerated. The hashes below identify the original uncommitted reference snapshot. The clean commit predates its Skynet and Anthropic additions. The historical JSON expectations are retained unchanged. Both sets run against the daemon.

The 2026-12-08 working tree of ken/happy-bot-kde supplied these fixtures. Its base commit was `533964562a3097875a1f2b68d3f54aa0d8f5198a`. Some reference files contained local edits. The SHA-256 hashes below identify the contents used.

Each response fixture contains the synthetic input config and the resulting Python health and settings replies. Missing config uses default_settings. Present config goes through validate_settings, then daemon_routes.health and daemon_routes.get_settings with an idle voice listener. The process tests supply isolated folder, terminal, ledger and daemon state values. invalid_fields.json contains rejected inputs and Python SettingsError messages.

| Reference file | SHA-256 |
|---|---|
| src/happy_bot/daemon_http.py | `4221fd0b7d21042a9b29f95b28ba07531aca98e42256609359d57e4c17420423` |
| src/happy_bot/daemon_routes.py | `dc6f70e61cac24cd68331b6ba6b4e39c382bdee4c9e07665c09d6428b039f521` |
| src/happy_bot/runtime_paths.py | `9a43b6d2d479840dff988b3355594c8c10eb678d6005a3d938c8ecb2f0bc8af5` |
| src/happy_bot/settings.py | `7db00cb357b1532f2048f97c95a4c130f289977a3be4f44af2e4d705dda78629` |
| src/happy_bot/ui_settings.py | `09e7e8ba857194fc34b88797f9a39399ebec0cc28ddd5d612007d1e41692bc98` |
| src/happy_bot/model_routing.py | `e044d442763bc1066873e1bc0c1780ddccdd3690507b24e7270db37c397c45c4` |
| src/happy_bot/network.py | `3a4de70699e58d43435eb53a9c627a034672c11b88580e4e3781ba0aa3106ea3` |
| src/happy_bot/spend.py | `42ded71a7208f91664a321f60d0e69cb7f7c34780ef59571c1464e27542598b4` |
| src/happy_bot/agent_loop.py | `7a9a7c1360af570103af46952f604314e3f3b9c13ba41fc5a39216b9b65e6022` |
| src/happy_bot/offline_setup.py | `b8e3167eb01254ca41b01f9dc25f97a2f9d5aa8786d552defc9acb856c44491a` |
| src/happy_bot/download_storage.py | `3411255ec36960fafa078c197327539dedb59cd2b98434bd5436cb7a1f72f5d9` |
| src/happy_bot/tools/shell.py | `294473b097567d41008d27f5d4a9b3074efa992eef4a9631dd902229b9921855` |
| plasmoid/io.github.dragonswithin.happybot/contents/ui/DaemonClient.qml | `aac9c8bfc7d6f21cddcd362775c807f3bedaa5c22d671508b08c8e088eb53a68` |
