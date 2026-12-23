//! Name-to-owner routing for one approved tool call: each operation runs in
//! the module that owns it, and the result becomes an `Answer` (text, an
//! optional card, a receipt or a hand-over). Called only by `approval`,
//! after the allowlist, argument validation and the permission gate.
use super::*;
use crate::session::phone::provider;

pub(super) async fn invoke(
    turn: &mut Turn,
    name: &str,
    args: &Value,
    mail: Option<crate::session::pim::PreparedMail>,
) -> Result<Answer> {
    if let Some(mail) = mail {
        return Ok(mail
            .deliver(&turn.session.settings().value, args)
            .await?
            .into());
    }
    match name {
        "search_documents" => Ok(super::super::meaning::tool(
            turn.session.clone(),
            required(args, "query")?,
            limit(args, "limit", 5, 10),
        )
        .await?
        .into()),
        "calculate" => Ok(super::super::answers::tool(
            required(args, "expression")?,
            turn.dry || turn.session.settings().value.agent.local_only,
        )
        .await?
        .into()),
        n if super::super::controls::NAMES.contains(&n) => {
            Ok(super::super::controls::run(&turn.session, n, args)
                .await?
                .into())
        }
        n if super::super::reminders::NAMES.contains(&n) => {
            Ok(super::super::reminders::run(n, args)?.into())
        }
        n if super::super::system_tools::NAMES.contains(&n) => {
            Ok(super::super::system_tools::run(turn, n, args).await?.into())
        }
        n if super::super::tasks::NAMES.contains(&n) => {
            let (s, n, args) = (turn.session.clone(), n.to_owned(), args.clone());
            Ok(
                gate::commit(move || super::super::tasks::run(&s, &n, &args))
                    .await?
                    .into(),
            )
        }
        n if super::super::photos::NAMES.contains(&n) => {
            let (text, card) = super::super::photos::run(&turn.session, args).await?;
            Ok(Answer {
                text,
                card,
                ..Default::default()
            })
        }
        n if super::super::pim::MAIL.contains(&n) => {
            Ok(
                super::super::pim::mail_tool(&turn.session.settings().value, n, args)
                    .await?
                    .into(),
            )
        }
        n if super::super::routines::NAMES.contains(&n) => {
            let (s, n, args) = (turn.session.clone(), n.to_owned(), args.clone());
            Ok(
                gate::commit(move || super::super::routines::run(&s, &n, &args))
                    .await?
                    .into(),
            )
        }
        n if super::super::office::NAMES.contains(&n) => {
            let workspace = turn.chat.workspace.clone();
            Ok(
                super::super::office::run(&turn.session, &workspace, n, args)
                    .await?
                    .into(),
            )
        }
        n if super::super::home::NAMES.contains(&n) => {
            Ok(
                super::super::home::run(&turn.session.settings().value, n, args)
                    .await?
                    .into(),
            )
        }
        n if super::super::pim::NAMES.contains(&n) => {
            let ready = super::super::pim::offered(&turn.session.settings().value, n);
            if !ready && let Some(found) = provider::stand_in(&turn.session, n, args).await {
                return Ok(found?.to_string().into());
            }
            Ok(
                super::super::pim::run(&turn.session.settings().value, n, args)
                    .await?
                    .into(),
            )
        }
        "select_workspace" => {
            turn.chat.workspace = workspace(required(args, "folder")?)?;
            Ok(format!("Project folder for this chat: {}", turn.chat.workspace).into())
        }
        "delegate_to_model" => {
            let target = required(args, "model")?.to_owned();
            Ok(Answer {
                text: format!(
                    "The router handed this request to {target}. Continue from the conversation. If the user asked you for an independent check, check the source yourself and report what you find."
                ),
                delegate: Some(target),
                ..Default::default()
            })
        }
        "ask_user" | "suggest_next" => basics::choices(name, args),
        "research_web" => {
            let query = required(args, "query")?;
            let mut results = Vec::new();
            if let Some(subjects) = args["subjects"].as_array() {
                if !(2..=3).contains(&subjects.len()) {
                    return Err(Fault::invalid("Compare two or three subjects."));
                }
                for subject in subjects {
                    let subject = subject
                        .as_str()
                        .ok_or_else(|| Fault::invalid("Give the subject name."))?;
                    results.extend(
                        search::web(&turn.session, &format!("{query} {subject}"), 5).await?,
                    );
                }
            } else {
                results = search::web(&turn.session, query, 10).await?;
            }
            Ok(json!(results).to_string().into())
        }
        "make_picture" => {
            let (text, card) =
                super::super::pictures::tool(&turn.session, args, turn.chat.temporary).await?;
            Ok(Answer {
                text,
                card: Some(card),
                ..Default::default()
            })
        }
        "set_wallpaper" => Ok(super::super::wallpapers::set(args).await?.into()),
        "wallpaper_choices" => {
            let (text, card) = super::super::wallpapers::choices(&turn.session, args).await?;
            Ok(Answer {
                text,
                card,
                ..Default::default()
            })
        }
        n if apps::NAMES.contains(&n) => {
            let terminal = turn.session.settings().value.agent.terminal.clone();
            Ok(apps::run(n, args, &terminal).await?.into())
        }
        n if defaults::NAMES.contains(&n) => Ok(defaults::run(n, args).await?.into()),
        n if visibility::NAMES.contains(&n) => Ok(visibility::run(n, args).await?.into()),
        n if updates::NAMES.contains(&n) => Ok(updates::run(n, args).await?.into()),
        n if phone::owns(n) => {
            let asker = turn.running().client.clone();
            Ok(phone::run(&turn.session, asker.key(), n, args)
                .await?
                .into())
        }
        #[cfg(target_os = "linux")]
        "recent_notifications" => {
            let since = notifications::since(args);
            let (here, there) = tokio::join!(
                desktop::run(&turn.session, name, args),
                provider::missed(&turn.session, since, args)
            );
            Ok(match there {
                Some(there) => format!("{}\n\n{there}", here?),
                None => here?,
            }
            .into())
        }
        "search_software" => {
            let reply = software::search(args).await?;
            Ok(Answer {
                text: reply.text,
                receipt: Some(reply.shown),
                ..Default::default()
            })
        }
        "browser_bookmarks" => Ok(pages::run(name, args).await?.into()),
        n if places::NAMES.contains(&n) || n == "read_web_page" => {
            // Settings can change while the approval waits. Check Local Only again here.
            if turn.session.settings().value.agent.local_only {
                return Err(Fault::denied(
                    "Local only is enabled. This connection was declined.",
                ));
            }
            if n == "read_web_page" {
                return Ok(pages::run(n, args).await?.into());
            }
            let placed = places::run(n, args).await?;
            Ok(Answer {
                text: placed.text,
                card: placed.card,
                ..Default::default()
            })
        }
        "list_app_tools" | "use_app_tool" => {
            Ok(turn.connected.run(&turn.session, name, args).await?.into())
        }
        n if n.contains("__") => {
            let text = turn.connected.run(&turn.session, n, args).await?;
            Ok(Answer {
                card: turn.connected.card(n, &text),
                text,
                ..Default::default()
            })
        }
        n if desktop::owns(n) => Ok(desktop::run(&turn.session, n, args).await?.into()),
        n if gate::owns(n) => gate::run(turn, n, args).await,
        _ => basics::run(turn, name, args).await,
    }
}
