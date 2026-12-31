use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::page;
use topcoat::view::{View, component, view};

use super::PRIVACY_TITLE;
use super::legal::{contact_email, legal_document};

const UPDATED: &str = "31 December 2026";

const DESCRIPTION: &str = "What data Zayden and its dashboard collect, why, how long it is kept, and how to have it removed.";

const CONTENTS: &[(&str, &str)] = &[
    ("discord", "Information from Discord"),
    ("features", "Data stored by each feature"),
    ("visibility", "What others can see"),
    ("ai", "AI features"),
    ("payments", "Payments and entitlements"),
    ("patreon", "Patreon connection"),
    ("youtube", "YouTube connection"),
    ("watch", "Jellyfin and Watch"),
    ("palworld", "Palworld"),
    ("third-parties", "Third parties"),
    ("security", "Storage and security"),
    ("retention", "How long data is kept"),
    ("rights", "Your choices and rights"),
    ("children", "Children"),
    ("changes", "Changes to this policy"),
];

#[page(with(Metadata::new().title(PRIVACY_TITLE).description(DESCRIPTION)))]
pub(crate) async fn privacy(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        legal_document(
            title: "Privacy Policy",
            updated: UPDATED,
            intro()
            legal_contents(entries: CONTENTS)
            discord_data()
            feature_data()
            visibility()
            ai_features()
            payments()
            patreon()
            youtube()
            jellyfin_watch()
            palworld()
            third_parties()
            security()
            retention()
            rights()
            minors()
            changes()
        )
    })
}

#[component]
pub(super) async fn legal_contents(
    cx: &Cx,
    entries: &[(&str, &str)],
) -> Result<impl View> {
    Ok(view! {
        <nav class="legal-callout" aria-labelledby="legal-contents">
            <p class="label" id="legal-contents">"On this page"</p>
            <ul>
                #[key(*id)]
                for (id, title) in entries {
                    <li><a href=(format!("#{id}"))>(*title)</a></li>
                }
            </ul>
        </nav>
    })
}

#[component]
async fn intro(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <p class="legal-lead">
            "Zayden is a Discord bot and web dashboard operated by Oscar Six "
            "(\"ViridianLink\", \"we\", \"us\"). This policy explains what information "
            "Zayden collects, why it is used, who it is shared with, and the choices "
            "you have. It covers the bot and the dashboard at zayden.viridian.icu."
        </p>
        <p>
            "Questions or requests about your data: "
            contact_email()
            "."
        </p>
        <p>
            "We do not sell personal information, and we do not use it for "
            "advertising. The dashboard sets no analytics or advertising cookies."
        </p>
    })
}

#[component]
async fn discord_data(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="discord">
            <h2>"Information from Discord"</h2>
            <h3>"Identifiers"</h3>
            <p>
                "To work at all, Zayden stores Discord user IDs, server (guild) IDs and "
                "the channel, role and message IDs a feature needs. Some features also "
                "store a username or display name, for example moderation records."
            </p>
            <h3>"Dashboard sign-in"</h3>
            <p>
                "You sign in to the dashboard with Discord. Zayden asks Discord for your "
                "profile, your server list and permission to update slash-command "
                "permissions in servers you manage. After sign-in we store:"
            </p>
            <ul>
                <li>
                    "a random session token, kept in an HttpOnly cookie in your "
                    "browser;"
                </li>
                <li>
                    "a matching session record holding your Discord user ID, the Discord "
                    "access token issued at sign-in (used to read your server list and "
                    "to update command permissions on your behalf) and an expiry time "
                    "seven days later."
                </li>
            </ul>
            <p>
                "Your server list is cached in memory for about a minute so pages load "
                "quickly. The sign-in request includes Discord's email scope, but "
                "Zayden does not store your Discord email address."
            </p>
            <h3>"Server settings"</h3>
            <p>
                "Server admins configure Zayden per server: which modules are on, the "
                "channels and roles each feature uses, and any text they write for the "
                "bot to post, such as greetings, rules or FAQ articles."
            </p>
        </section>
    })
}

#[component]
async fn feature_data(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="features">
            <h2>"Data stored by each feature"</h2>
            <p>
                "Zayden only stores data for the features a server uses. Zayden does "
                "not keep a copy of ordinary chat messages, with two exceptions: what "
                "members write in a marketplace forum, as described under Marketplace, "
                "and recent messages in servers that log deleted and edited messages, "
                "as described under Logs."
            </p>
            <ul>
                <li>
                    <strong>"Levels: "</strong>
                    "XP, level, message count and the time XP was last awarded, per "
                    "server. The count is kept, not the messages."
                </li>
                <li>
                    <strong>"XP from activities: "</strong>
                    "so that each activity, such as a trivia answer, a game, a solved "
                    "ticket or an accepted suggestion, pays only once, a record of your "
                    "user ID, which activity it was and when. Zayden also counts how "
                    "many of each kind you did that day."
                </li>
                <li>
                    <strong>"Voice time: "</strong>
                    "in servers that use levels, how many minutes you spend in voice "
                    "channels with at least one other person. Time while deafened or in "
                    "the server's AFK channel is not counted. Who is in which channel is "
                    "held in memory only, and Zayden never listens to or records voice."
                </li>
                <li>
                    <strong>"Leaderboards and rewards: "</strong>
                    "your totals for games and activities by week, by month and "
                    "overall, the boards you won, and the reward roles Zayden gave you."
                </li>
                <li>
                    <strong>"Economy and games: "</strong>
                    "coin and gem balances, inventory, active items, goals, mining "
                    "progress, game statistics and daily or gift cooldowns."
                </li>
                <li>
                    <strong>"Daily chess: "</strong>
                    "how many tries you used on each puzzle, whether and when you solved "
                    "it, and whether you looked at the solution first."
                </li>
                <li>
                    <strong>"Gold stars and bingo: "</strong>
                    "star counts, and your daily bingo card."
                </li>
                <li>
                    <strong>"Family: "</strong>
                    "partner, parent, child and block relationships within a server."
                </li>
                <li>
                    <strong>"Support tickets and FAQ: "</strong>
                    "ticket thread IDs, the opener and helper of a thread and activity "
                    "times used for idle and stale reminders, links saved by helpers, "
                    "and FAQ articles written by admins or generated from solved "
                    "tickets (see AI features)."
                </li>
                <li>
                    <strong>"Suggestions: "</strong>
                    "only the channels and vote thresholds; suggestions themselves stay "
                    "as Discord messages."
                </li>
                <li>
                    <strong>"Reaction roles: "</strong>
                    "which emoji on which message grants which role."
                </li>
                <li>
                    <strong>"Greetings: "</strong>
                    "the morning and night messages, image links and cooldowns a server "
                    "sets."
                </li>
                <li>
                    <strong>"Looking for group: "</strong>
                    "your posts (activity, description, start time, group size), who "
                    "joined, and the time zone you set."
                </li>
                <li>
                    <strong>"Marketplace: "</strong>
                    "your posts (item, condition, price, country, where you ship to and "
                    "who pays for shipping), when they run out, who showed interest in "
                    "them and at which price, and trades: "
                    "both members, which of them named it, whether it was confirmed and "
                    "when. Photos, videos and "
                    "links go straight to Discord and are not stored. We keep a "
                    "fingerprint of each, a number that can't be turned back into the "
                    "file or link, to tell the server's moderators when another member "
                    "posts the same one. Zayden looks for "
                    "certain words, email addresses and phone numbers in replies to a "
                    "post. A reply that has one is copied to the server's log channel on "
                    "Discord, without the address or number. So is a post that someone "
                    "makes there without the form. New posts, edits, trades and reports go "
                    "to that channel too, or reports to one of their own, so the server's "
                    "moderators can see them."
                </li>
                <li>
                    <strong>"Confirmed trades: "</strong>
                    "for each trade that the other person confirmed: your user ID, "
                    "theirs, whether you sold, bought or traded, and when. If a "
                    "moderator cancels one, who did it and why."
                </li>
                <li>
                    <strong>"Forms: "</strong>
                    "what you typed in a marketplace form, so you can correct or finish "
                    "it."
                </li>
                <li>
                    <strong>"Temporary voice channels: "</strong>
                    "the channel owner, trusted and invited members, the channel "
                    "password if you set one, and whether the channel persists."
                </li>
                <li>
                    <strong>"Honeypot moderation: "</strong>
                    "the decoy channel and its settings. Anyone who posts there is "
                    "soft-banned (banned and unbanned) to remove their recent messages, or "
                    "stays banned, depending on the server's settings and earlier "
                    "infractions. Each time is stored as an infraction, as described "
                    "under Moderation."
                </li>
                <li>
                    <strong>"Moderation: "</strong>
                    "infractions: the member's ID and username, the moderator's ID and "
                    "username, the type, points, reason and date. When staff lift a ban, "
                    "we store when and how many points are left. Moderators can also "
                    "stop a member from moving coins, earning XP, being named on "
                    "leaderboards, making suggestions or using the marketplace in their "
                    "server. For that we "
                    "store the member's and the moderator's IDs, what was restricted, "
                    "the reason, when it started and when it ends."
                </li>
                <li>
                    <strong>"Logs: "</strong>
                    "a server can pick channels on Discord where Zayden posts what "
                    "happened there. For each infraction, honeypot ban and restriction: "
                    "the member's and the moderator's ID, the member's username, the "
                    "points and the reason. For each role that a rule gives or takes "
                    "away: the member's ID, the role and the rule. For each ticket that "
                    "is solved or closed: its title, and the IDs of who opened it and who "
                    "closed it. For each changed setting: the ID of who changed it, and "
                    "the old and the new value, except for secrets and message texts. "
                    "That includes the ID and the support link of a helper, and the name "
                    "of a connected YouTube channel or Patreon account. "
                    "For each change that staff or other bots make to the server or its "
                    "members in Discord, such as a new channel, a role, a kick or a ban: "
                    "the ID of who did it, the ID or the name of what was changed, the "
                    "old and the new value, and the reason. "
                    "If the server picks a channel for it: for each member who joins or "
                    "leaves, their ID and username, and for a join also when their "
                    "account was made; and each time someone joins, leaves or switches a "
                    "voice channel, their ID, their username and the channels. "
                    "If the server picks a channel for deleted and edited messages, we "
                    "keep each new message in the server for a while: its text, the "
                    "names of its files but not the files, and the ID and username of "
                    "who wrote it. We keep it for 24 hours after it was sent or edited, "
                    "or for 7 days in servers with Pro and 30 days in servers with "
                    "Ultra. The text, the names of the files and the username are "
                    "stored encrypted. When the message is deleted, so is our copy, "
                    "unless Zayden missed that, for example while it was offline, or "
                    "the whole channel was deleted. Then it goes when its time is up. "
                    "When a message is deleted or edited, "
                    "Zayden posts in the log channel who wrote it, where and when, and "
                    "the old and the new text. For messages that the server leaves out, "
                    "such as those of some roles or of bots, we keep only the ID of the "
                    "message, for 30 days. In channels it leaves out, we keep nothing. "
                    "What we kept before the server left something out goes with its "
                    "message or when its time is up. "
                    "When someone changes one of these channels or sends a test "
                    "entry, their ID is posted too. We store which channels were "
                    "picked, and which channels, roles and members (by ID) are left "
                    "out. An entry waits in memory or in our database until it is "
                    "posted, or for about two days at most if it can't be. One with the "
                    "text of a message waits only in memory. After that only the server "
                    "has it, and decides who can read it and how long it stays."
                </li>
                <li>
                    <strong>"Music: "</strong>
                    "server music settings (DJ role, volume, auto-disconnect, 24/7 and "
                    "autoplay, announcement channel). The queue is held in memory only."
                </li>
                <li>
                    <strong>"Verification and roles: "</strong>
                    "the verified role and other role settings."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn visibility(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="visibility">
            <h2>"What others can see"</h2>
            <p>
                "Zayden shows some of this data to other members, and you choose what. "
                "Use "
                <code>"/me privacy"</code>
                " in Discord or the "
                <a href="/account/privacy">"privacy settings"</a>
                " on the dashboard. Your choices apply in every server and to Zayden's "
                "sibling bots. We store each setting you change and when you changed it."
            </p>
            <ul>
                <li>
                    <strong>"Profile card: "</strong>
                    "anyone in a server with you can open your card there. It shows your "
                    "level, casino balance, counting, arcade and trivia scores, gold "
                    "stars, confirmed trades, family, badges and leaderboard wins unless you turn them "
                    "off. Your watch streak, Deadlock rank and linked accounts stay "
                    "hidden unless you turn them on."
                </li>
                <li>
                    <strong>"Trade history: "</strong>
                    "your marketplace posts show how many trades others confirmed, with "
                    "how many different people, and when you joined the server. Everyone "
                    "who can see the post sees this. If you turn it off, the post says "
                    "that your trade history is hidden. When a trade is waiting for an "
                    "answer, the question and the answer appear in the post too, with "
                    "both names. The server's moderators see the numbers of both members "
                    "in its log channel, even if you turned this off."
                </li>
                <li>
                    <strong>"Leaderboards: "</strong>
                    "your name is shown next to your place, and some boards cover every "
                    "server Zayden is in. If you turn this off you keep your place but "
                    "appear as \"Hidden member\"."
                </li>
                <li>
                    <strong>"Direct messages: "</strong>
                    "Zayden sends you counting notices, group reminders, voice invites "
                    "and questions about marketplace trades unless you turn them off."
                </li>
                <li>
                    <strong>"Trivia about what you watch: "</strong>
                    "off unless you turn it on, as described under Jellyfin and Watch."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn ai_features(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="ai">
            <h2>"AI features"</h2>
            <p>
                "Some features send text to an AI provider through an "
                "OpenRouter-compatible API (currently OpenRouter), which forwards it "
                "to the model that answers. Zayden does not store these conversations."
            </p>
            <ul>
                <li>
                    <strong>"Chat replies: "</strong>
                    "only in channels where a server admin has turned AI on, and only "
                    "when you mention the bot. Zayden sends your message, the messages "
                    "it replies to, and the display names of their authors (and of "
                    "anyone mentioned)."
                </li>
                <li>
                    <strong>"Support triage and answers: "</strong>
                    "when a server enables it, the title and opening post of a new "
                    "support ticket, any screenshots attached to it and questions "
                    "asked of the FAQ are sent so the bot can suggest an answer."
                </li>
                <li>
                    <strong>"FAQ generation: "</strong>
                    "when a server enables it, the transcript of a solved ticket is sent "
                    "to draft an FAQ article. Speakers are replaced with anonymous "
                    "labels, and email addresses, IP addresses, Discord IDs, mentions "
                    "and API tokens are redacted first. The resulting article is stored "
                    "for that server."
                </li>
                <li>
                    <strong>"Watch recommendations: "</strong>
                    "the mood or description you type is sent to turn it into search "
                    "filters."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn payments(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="payments">
            <h2>"Payments and entitlements"</h2>
            <p>
                "Payments are made on Ko-fi or through Discord. Zayden never sees your "
                "card or bank details."
            </p>
            <h3>"Ko-fi"</h3>
            <ul>
                <li>
                    "To link a Ko-fi membership, you enter the email you use on Ko-fi. "
                    "Zayden stores only a SHA-256 hash of that address with your "
                    "Discord user ID, never the address itself."
                </li>
                <li>
                    "Ko-fi notifies Zayden of subscription payments. The email in the "
                    "notification is hashed to find your account and is not stored. "
                    "We record the resulting entitlement: the Ko-fi transaction ID, "
                    "tier, and when it was granted and expires."
                </li>
                <li>
                    "For game-server hosting payments we also keep the payment's "
                    "reference, tier name, amount, currency and which server it paid "
                    "for. A claim code in the payment message is read to match it; the "
                    "message itself is not stored."
                </li>
            </ul>
            <h3>"Discord purchases"</h3>
            <p>
                "If you buy premium through Discord, Discord tells Zayden about the "
                "entitlement and we record the tier, the user or server it applies to, "
                "and its dates."
            </p>
            <h3>"Game-server hosting"</h3>
            <p>
                "When you start a hosted game server, Zayden creates an account for you "
                "on the Pelican game-server panel we host ourselves. The account gets a "
                "username, "
                "your Discord display name, and a placeholder email address built from "
                "your Discord ID (not your real email). Its password is generated, sent "
                "to you in a Discord direct message, and not stored by Zayden."
            </p>
            <p>
                "We keep a record of each server: owner, game, plan, resources, price, "
                "billing state, trial and paid-until dates, claim code and address."
            </p>
        </section>
    })
}

#[component]
async fn patreon(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="patreon">
            <h2>"Patreon connection"</h2>
            <p>
                "A server admin can connect a Patreon creator account so new posts are "
                "announced in Discord. Zayden asks Patreon for the creator's identity, "
                "campaign and posts, and permission to register a webhook."
            </p>
            <ul>
                <li>
                    "Stored: the campaign ID, creator name, OAuth access and refresh "
                    "tokens (so new posts can be read), the webhook ID and secret, and "
                    "who connected it."
                </li>
                <li>
                    "Cached for announcements: each post's ID, title, link, content, "
                    "thumbnail, whether it is public, and when it was published and "
                    "announced."
                </li>
                <li>
                    "Disconnecting from the dashboard removes the webhook from Patreon "
                    "and deletes the connection, including the tokens. Once no server "
                    "is connected to the campaign, its cached posts are deleted too. "
                    "The server's announcement settings are kept."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn youtube(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="youtube">
            <h2>"YouTube connection"</h2>
            <p>
                <strong>"Zayden uses YouTube API Services."</strong>
                " A server admin can connect a YouTube channel so its new uploads are "
                "announced in a Discord channel they choose."
            </p>
            <h3>"When you connect"</h3>
            <p>
                "You sign in with Google and grant read-only YouTube access. Zayden "
                "makes a single request, "
                <code>"channels.list?mine=true"</code>
                ", and "
                "reads only your channel ID, channel title and uploads-playlist ID."
            </p>
            <p>
                <strong>
                    "The Google access token is revoked immediately after that request "
                    "and is never stored."
                </strong>
                " Zayden cannot read any private data from your Google account "
                "afterwards."
            </p>
            <h3>"After you connect"</h3>
            <p>
                "Zayden reads only public upload data for the channel, using its own "
                "API key rather than your credentials. It also subscribes to YouTube's "
                "push notifications so it hears about new uploads quickly."
            </p>
            <h3>"What is stored"</h3>
            <ul>
                <li>"The channel ID, title and uploads-playlist ID."</li>
                <li>
                    "Public video IDs, titles and publish times, and when each was announced."
                </li>
                <li>"The push-notification subscription secret and its expiry."</li>
                <li>
                    "Which Discord server connected the channel, who connected it, and "
                    "the announcement channel."
                </li>
            </ul>
            <h3>"Disconnecting and revoking"</h3>
            <p>
                "Disconnecting from the dashboard removes the server's connection and "
                "stops announcements. Once no server uses the channel, Zayden "
                "unsubscribes from its push notifications and deletes its stored video "
                "list. The channel's ID, title, uploads-playlist ID and subscription "
                "secret are kept so it can be reconnected, until deletion is requested "
                "at "
                contact_email()
                ". You can also revoke Zayden's access at any time "
                "at "
                <a href="https://security.google.com/settings/security/permissions">
                    "https://security.google.com/settings/security/permissions"
                </a>
                "."
            </p>
            <p>
                "Google's handling of your data is described in the "
                <a href="https://policies.google.com/privacy">
                    "Google Privacy Policy"
                </a>
                "."
            </p>
            <p class="legal-callout">
                "Zayden's use and transfer of information received from Google APIs will "
                "adhere to the "
                <a
                    href="https://developers.google.com/terms/api-services-user-data-policy"
                >
                    "Google API Services User Data Policy"
                </a>
                ", including the Limited Use requirements."
            </p>
        </section>
    })
}

#[component]
async fn jellyfin_watch(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="watch">
            <h2>"Jellyfin and Watch"</h2>
            <p>
                "These features use a Jellyfin media server and its Jellyseerr request "
                "service, both run by us."
            </p>
            <ul>
                <li>
                    <strong>"Linked accounts: "</strong>
                    "your Discord ID with your Jellyfin user ID and username, your "
                    "Jellyseerr user ID, and any Letterboxd or Serializd username you "
                    "add. Unlinking deletes the link."
                </li>
                <li>
                    <strong>"Watch parties: "</strong>
                    "the host, title, schedule and channel. Guests get a temporary "
                    "Jellyfin account that is deleted after the party."
                </li>
                <li>
                    <strong>"Games: "</strong>
                    "rounds played, who answered, and each player's points."
                </li>
                <li>
                    <strong>"Playback stats: "</strong>
                    "seconds watched and items played per day, read from the Jellyfin "
                    "server, for streaks and statistics. Your streak is private unless "
                    "you share it."
                </li>
                <li>
                    <strong>"Trivia about what you watch: "</strong>
                    "only if you turn it on. Trivia in your servers may then ask which "
                    "film or show you watched most recently, with your name in the "
                    "question and the title as the answer. Turning it off stops new "
                    "questions; ones already asked stay in that server's trivia history."
                </li>
                <li>
                    <strong>"Letterboxd and Serializd: "</strong>
                    "if you add a username, Zayden reads that account's public diary "
                    "from those sites."
                </li>
                <li>
                    <strong>"Content warnings: "</strong>
                    "film and show titles are looked up on DoesTheDogDie; no personal "
                    "data is sent."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn palworld(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="palworld">
            <h2>"Palworld"</h2>
            <ul>
                <li>
                    <strong>"Player links: "</strong>
                    "your Discord ID with your Palworld player ID, in-game name and the "
                    "host you play on."
                </li>
                <li>
                    <strong>"Save uploads: "</strong>
                    "save files you upload are stored on our server with an expiry "
                    "time, and the file and its record are deleted automatically once "
                    "it passes."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn third_parties(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="third-parties">
            <h2>"Third parties"</h2>
            <p>"Zayden shares data only as needed to provide each feature:"</p>
            <ul>
                <li>
                    <strong>"Discord: "</strong>
                    "the platform Zayden runs on; everything the bot does goes through "
                    "Discord's API. "
                    <a href="https://discord.com/privacy">"Discord Privacy Policy"</a>
                    "."
                </li>
                <li>
                    <strong>"OpenRouter and the AI model provider: "</strong>
                    "the text described under AI features."
                </li>
                <li>
                    <strong>"Patreon: "</strong>
                    "to read a connected creator's posts and manage its webhook."
                </li>
                <li>
                    <strong>"Google / YouTube: "</strong>
                    "to verify channel ownership and read public uploads, as described "
                    "above."
                </li>
                <li>
                    <strong>"Ko-fi: "</strong>
                    "processes membership and hosting payments and notifies Zayden of "
                    "them."
                </li>
                <li>
                    <strong>"Music sources: "</strong>
                    "the search terms or links you request are sent to the service that "
                    "hosts the audio, such as "
                    "Spotify or an internet radio station."
                </li>
                <li>
                    <strong>"Letterboxd and Serializd: "</strong>
                    "only the username you choose to add."
                </li>
                <li>
                    <strong>"DoesTheDogDie: "</strong>
                    "titles only, no personal data."
                </li>
                <li>
                    <strong>"Cloudflare: "</strong>
                    "hosting and the network tunnel that serves the dashboard, so it "
                    "handles web traffic to and from the site."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn security(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="security">
            <h2>"Storage and security"</h2>
            <p>
                "Data is kept in a self-hosted PostgreSQL database, and the Jellyfin "
                "media server and Pelican game-server panel also run on infrastructure "
                "we operate. API keys, client "
                "secrets and other credentials are kept in server-side configuration "
                "and are never sent to your browser. Session cookies are HttpOnly and "
                "sent only over HTTPS, and Ko-fi emails are stored only as hashes. The "
                "text of messages kept for a server's log is encrypted in the "
                "database. No "
                "system is perfectly secure, but we limit what we keep to what each "
                "feature needs."
            </p>
        </section>
    })
}

#[component]
async fn retention(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="retention">
            <h2>"How long data is kept"</h2>
            <ul>
                <li>
                    "Dashboard sessions expire after seven days and expired sessions "
                    "are deleted every hour. Logging out deletes your session at once."
                </li>
                <li>"The cached server list lasts about a minute."</li>
                <li>
                    "The record that an activity was already counted is deleted after "
                    "90 days. Your count of a day's activities is deleted the next time "
                    "you earn XP from an activity on a later day."
                </li>
                <li>
                    "A restriction set by a moderator is deleted when it is lifted, or "
                    "within an hour of ending."
                </li>
                <li>"A form you didn't finish is deleted after 24 hours."</li>
                <li>
                    "Marketplace posts, the interest in them, their trades and the "
                    "fingerprints of their files are deleted "
                    "180 days after the post closes. A post closes after 30 days without "
                    "a sign of its owner. What was posted stays on Discord "
                    "until the server deletes it. The record of each confirmed trade is "
                    "kept, with who it was with and when, because it is your history in "
                    "that server."
                </li>
                <li>
                    "Messages kept for a server's log are deleted within an hour of "
                    "reaching 24 hours, or 7 or 30 days in servers with Pro or Ultra. If "
                    "the server switches that log off or removes Zayden, they are "
                    "deleted within about an hour."
                </li>
                <li>
                    "The Google access token is revoked and discarded at connect time."
                </li>
                <li>
                    "A YouTube channel's stored video list, and a Patreon campaign's "
                    "cached posts, are deleted once no server is connected to them."
                </li>
                <li>"Palworld save uploads are deleted when they expire."</li>
                <li>"Watch-party guest accounts are deleted after the party."</li>
                <li>
                    "Hosted game servers are deleted when an unpaid trial ends, or after "
                    "the grace period once a subscription lapses."
                </li>
                <li>
                    "When Zayden is removed from a server, that server's settings and "
                    "feature data are kept for 30 days, so everything comes back if "
                    "Zayden is added again. After 30 days they are deleted "
                    "automatically, along with the server's Patreon and YouTube "
                    "connections. If one of Zayden's sibling bots is still in the "
                    "server, the 30 days start when the last of them leaves."
                </li>
                <li>
                    "Everything else is kept until deletion is requested. This "
                    "includes data that belongs to you rather than to a server, such "
                    "as economy balances, linked accounts and privacy settings, and "
                    "looking-for-group posts and temporary voice channel records, which "
                    "are not linked to a server in our database."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn rights(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="rights">
            <h2>"Your choices and rights"</h2>
            <ul>
                <li>
                    "To access, correct or delete your data, email "
                    contact_email()
                    " from an address we can reply to and include your Discord user ID."
                </li>
                <li>
                    "Server admins can disconnect Patreon and YouTube, turn modules and "
                    "AI replies off, and change settings from the dashboard at any time."
                </li>
                <li>
                    "You can choose what others see, unlink your Jellyfin account and "
                    "log out of the dashboard yourself."
                </li>
                <li>
                    "Depending on where you live you may have further rights, such as "
                    "to object to processing or to complain to your data protection "
                    "authority."
                </li>
            </ul>
        </section>
    })
}

#[component]
async fn minors(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="children">
            <h2>"Children"</h2>
            <p>
                "Zayden follows Discord's minimum age requirements and is not directed "
                "at children under 13. If you believe a child under 13 has given us "
                "information, contact us and we will delete it."
            </p>
        </section>
    })
}

#[component]
async fn changes(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section id="changes">
            <h2>"Changes to this policy"</h2>
            <p>
                "When this policy changes, we update this page and the \"Last updated\" "
                "date at the top."
            </p>
        </section>
    })
}
