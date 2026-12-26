//! Typed wrappers for all 26 freshGram host API namespaces.

mod media;
mod messages;
mod misc;
mod net;
mod storage;

pub use media::{
    CropRect, ImageApi, ImageFormat, ImageInfo, ImageResult, MediaApi, MediaData, ResizeFit,
};
pub use messages::{
    EditMediaOptions, MediaKind, MessagesApi, PollOptions, SendMediaOptions, SendOptions, Sent,
};
pub use misc::{
    AccountApi, AccountInfo, AppSettings, BadgesApi, BotsApi, ButtonAnswer, ChannelInfo,
    ChannelsApi, ChatInfo, ChatsApi, ClipboardApi, ComposerApi, ContactInfo, ContactsApi, FilesApi,
    FolderEntry, FolderInfo, FolderList, FoldersApi, FsApi, GhostApi, GhostState, InlineResult,
    MemberInfo, NotifyApi, NotifyRule, PickedFile, PluginsApi, SettingsApi, SettingsUpdate,
    StarsApi, StickersApi, TimersApi, ToastOptions, UiApi, UserInfo, UsersApi,
};
pub use net::{FetchOptions, NetApi, Response, Socket, WebSocket, WsMessage};
pub use storage::{Rows, SqlApi, SqlStatement, StorageApi, StorageSlot, StorageUsage};
