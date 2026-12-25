//! Text for the native menus in every interface language, following the wording macOS itself
//! uses in its menus in that language (拷貝, 縮到最小, ⋯ in Traditional Chinese; しまう in
//! Japanese).

use cm_model::Language;

macro_rules! labels {
    ($($label:ident => $english:literal, $traditional:literal, $simplified:literal, $japanese:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        // Windows has no menu bar; only the menu bar extra uses some of these there.
        #[cfg_attr(windows, allow(dead_code))]
        pub(crate) enum Label {
            $($label,)+
        }

        impl Label {
            #[cfg(test)]
            pub(crate) const ALL: &[Label] = &[$(Self::$label,)+];

            pub(crate) fn text(self, language: Language) -> &'static str {
                match language {
                    Language::En => match self {
                        $(Self::$label => $english,)+
                    },
                    Language::ZhTw => match self {
                        $(Self::$label => $traditional,)+
                    },
                    Language::ZhCn => match self {
                        $(Self::$label => $simplified,)+
                    },
                    Language::Ja => match self {
                        $(Self::$label => $japanese,)+
                    },
                }
            }
        }
    };
}

labels! {
    About => "About Claude Manager", "關於 Claude Manager",
        "关于 Claude Manager", "Claude Manager について";
    Settings => "Settings…", "設定⋯",
        "设置…", "設定…";
    Services => "Services", "服務",
        "服务", "サービス";
    Hide => "Hide Claude Manager", "隱藏 Claude Manager",
        "隐藏 Claude Manager", "Claude Manager を非表示";
    HideOthers => "Hide Others", "隱藏其他",
        "隐藏其他", "ほかを非表示";
    ShowAll => "Show All", "顯示全部",
        "全部显示", "すべてを表示";
    Quit => "Quit Claude Manager", "結束 Claude Manager",
        "退出 Claude Manager", "Claude Manager を終了";
    HideDesktop => "Hide Claude", "隱藏 Claude",
        "隐藏 Claude", "Claude を非表示";
    QuitDesktop => "Quit Claude", "結束 Claude",
        "退出 Claude", "Claude を終了";
    HideChrome => "Hide Chrome", "隱藏 Chrome",
        "隐藏 Chrome", "Chrome を非表示";
    QuitChrome => "Quit Chrome", "結束 Chrome",
        "退出 Chrome", "Chrome を終了";
    QuitAndStopAll => "Stop All Accounts and Quit", "全部停止並結束",
        "全部停止并退出", "すべて停止して終了";

    File => "File", "檔案",
        "文件", "ファイル";
    NewAccount => "New Account…", "新增帳號⋯",
        "新建账号…", "新規アカウント…";
    NewClaudeTab => "New Claude Conversation", "新增 Claude 對話",
        "新建 Claude 对话", "新規 Claude 会話";
    NewCodexTab => "New Codex Conversation", "新增 Codex 對話",
        "新建 Codex 对话", "新規 Codex 会話";
    NewShellTab => "New Shell", "新增 Shell",
        "新建 Shell", "新規シェル";
    ReopenTab => "Reopen Last Closed Conversation", "重新開啟上次關閉的對話",
        "重新打开上次关闭的对话", "最後に閉じた会話を開く";
    ShareFolder => "Share Folder…", "共用資料夾⋯",
        "共享文件夹…", "フォルダを共有…";
    CloseTab => "Close Conversation", "關閉對話",
        "关闭对话", "会話を閉じる";
    CloseWindow => "Close Window", "關閉視窗",
        "关闭窗口", "ウインドウを閉じる";

    Edit => "Edit", "編輯",
        "编辑", "編集";
    Undo => "Undo", "還原",
        "撤销", "取り消す";
    Redo => "Redo", "重做",
        "重做", "やり直す";
    Cut => "Cut", "剪下",
        "剪切", "カット";
    Copy => "Copy", "拷貝",
        "拷贝", "コピー";
    Paste => "Paste", "貼上",
        "粘贴", "ペースト";
    SelectAll => "Select All", "全選",
        "全选", "すべてを選択";
    Find => "Find…", "尋找⋯",
        "查找…", "検索…";
    FindNext => "Find Next", "尋找下一個",
        "查找下一个", "次を検索";
    FindPrevious => "Find Previous", "尋找上一個",
        "查找上一个", "前を検索";
    ClearTerminal => "Clear Terminal", "清除終端機",
        "清除终端", "ターミナルを消去";

    View => "View", "顯示方式",
        "显示", "表示";
    Overview => "Account Overview", "帳號總覽",
        "账号总览", "アカウントの概要";
    ToggleSidebar => "Toggle Sidebar", "切換側邊欄",
        "切换边栏", "サイドバーを切り替える";
    BiggerText => "Bigger Text", "放大文字",
        "放大文字", "文字を大きく";
    SmallerText => "Smaller Text", "縮小文字",
        "缩小文字", "文字を小さく";
    ActualSize => "Actual Size", "實際大小",
        "实际大小", "実際のサイズ";
    FullScreen => "Enter Full Screen", "進入全螢幕",
        "进入全屏幕", "フルスクリーンにする";

    Account => "Account", "帳號",
        "账号", "アカウント";
    StartAccount => "Start Account", "啟動帳號",
        "启动账号", "アカウントを起動";
    StopAccount => "Stop Account", "停止帳號",
        "停止账号", "アカウントを停止";
    PreviousTab => "Show Previous Conversation", "顯示上一個對話",
        "显示上一个对话", "前の会話を表示";
    NextTab => "Show Next Conversation", "顯示下一個對話",
        "显示下一个对话", "次の会話を表示";

    Window => "Window", "視窗",
        "窗口", "ウインドウ";
    Minimize => "Minimize", "縮到最小",
        "最小化", "しまう";
    Zoom => "Zoom", "縮放",
        "缩放", "拡大／縮小";
    BringAllToFront => "Bring All to Front", "將此程式的所有視窗移至最前",
        "前置全部窗口", "すべてを手前に移動";

    OpenApp => "Open Claude Manager", "開啟 Claude Manager",
        "打开 Claude Manager", "Claude Manager を開く";
    StopAll => "Stop All", "全部停止",
        "全部停止", "すべて停止";
    Quiet => "Do Not Disturb", "勿擾",
        "免打扰", "おやすみモード";
    QuietHour => "For 1 Hour", "1 小時",
        "1 小时", "1 時間";
    // The next one, which is today's after midnight.
    QuietMorning => "Until 8 AM", "到早上 8 點",
        "到早上 8 点", "朝 8 時まで";
    QuietEnd => "Turn Off Do Not Disturb", "結束勿擾",
        "结束免打扰", "おやすみモードを終了";
    NoAccounts => "No Accounts", "沒有帳號",
        "没有账号", "アカウントなし";
    Connecting => "Connecting to the Background Service…", "正在連線到背景服務⋯",
        "正在连接后台服务…", "バックグラウンドサービスに接続中…";
    Running => "Running", "執行中",
        "运行中", "実行中";
    Starting => "Starting", "正在啟動",
        "正在启动", "起動中";
    Stopping => "Stopping", "正在停止",
        "正在停止", "停止中";
    Stopped => "Stopped", "已停止",
        "已停止", "停止済み";
    Failed => "Couldn't Start", "無法啟動",
        "无法启动", "起動できません";
    Moving => "Moving", "正在搬移",
        "正在移动", "移動中";
    Deleting => "Deleting", "正在刪除",
        "正在删除", "削除中";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_has_text_in_every_language() {
        for label in Label::ALL {
            for &language in Language::ALL {
                assert!(!label.text(language).trim().is_empty(), "{label:?}");
                if language != Language::En {
                    assert_ne!(
                        label.text(Language::En),
                        label.text(language),
                        "{label:?} is not translated into {language}"
                    );
                }
            }
        }
    }
}
