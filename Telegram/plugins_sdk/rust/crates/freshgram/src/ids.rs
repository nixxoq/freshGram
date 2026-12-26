use serde::{Deserialize, Serialize};

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        #[expect(clippy::exhaustive_structs, reason = "transparent newtype over i64 identifier")]
        pub struct $name(pub i64);

        impl $name {
            /// Wraps a raw numeric identifier.
            #[must_use]
            pub fn new(raw: i64) -> Self {
                Self(raw)
            }

            /// Returns the underlying integer value.
            #[must_use]
            pub fn get(self) -> i64 {
                self.0
            }
        }

        impl From<i64> for $name {
            fn from(value: i64) -> Self {
                Self(value)
            }
        }

        impl From<$name> for i64 {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

define_id!(
    /// Identifier of a Telegram chat (user, group, or channel).
    ChatId
);
define_id!(
    /// Identifier of a Telegram message (server ID or negative local ID).
    MessageId
);
define_id!(
    /// Identifier of a Telegram user.
    UserId
);
define_id!(
    /// Identifier of a Telegram channel or supergroup.
    ChannelId
);
define_id!(
    /// Identifier of a Telegram chat folder.
    FolderId
);
define_id!(
    /// Identifier of a Telegram sticker document.
    StickerId
);
define_id!(
    /// Identifier of a forum topic thread.
    TopicId
);
define_id!(
    /// Identifier of an asynchronous host call or provider request ticket.
    TicketId
);
