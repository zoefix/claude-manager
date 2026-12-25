import type { Language } from '@/ipc/types';

// Development only: what Claude, a member and a plugin might have written, in each language.

type Brief =
  | 'ask'
  | 'formats'
  | 'command'
  | 'write'
  | 'plan'
  | 'session'
  | 'merge'
  | 'done'
  | 'signIn'
  | 'moved'
  | 'notMoved'
  | 'notStarted'
  | 'quota'
  | 'quotaCodexBack'
  | 'quotaWorkspace'
  | 'files'
  | 'byHand'
  | 'notHere'
  | 'hidden';

export interface SampleTexts {
  lab: string;
  lead: string;
  login: string;
  imports: string;
  exports: string;
  speed: string;
  report: string;
  ask: string;
  options: readonly { label: string; description?: string; isRecommended?: boolean }[];
  formats: string;
  pdf: string;
  keepButton: string;
  when: string;
  /** As long as a member's question may get. */
  longAsk: string;
  /** What git said of a merge that cannot be taken in here. */
  notHere: string;
  restore: string;
  done: string;
  plan: string;
  weather: string;
  storm: string;
  rain: string;
  note: string;
  /** On one line, as the daemon words them. */
  briefs: Record<Brief, string>;
}

const zhCN: SampleTexts = {
  lab: '实验室',
  lead: '驾驶员',
  login: '登录页改版',
  imports: '修复导入',
  exports: '导出功能',
  speed: '首页加载速度',
  report: '每周报表',
  ask: '新用户第一次登录，要用哪一种方式？',
  options: [
    { label: '邮箱验证码', description: '不用记密码，收信输入六位数就能进去', isRecommended: true },
    { label: '通行密钥', description: '最安全，但旧手机不支持' },
    { label: '继续用密码' },
  ],
  formats: '导出要先支持哪几种格式？',
  pdf: '排版要多花一天',
  keepButton: '要不要保留旧的导出按钮？',
  when: '什么时候上线？',
  longAsk:
    '这次改动比原来想的大，先跟你说清楚再问。\n登录表单现在分成两步：先问邮箱，再收六位验证码。旧的密码登录还在，放在“其他方式”里。数据库多了一张表，用来记验证码什么时候过期，迁移大约要三分钟，这段时间不能登录。我在测试环境跑过两遍，新用户和老用户都能进去，只有一种情况没试：同一个邮箱在两台电脑上同时要验证码。\n另外，发信用的是现在的服务商，每天最多一万封，超过以后的验证码要等到第二天才会寄出去。按上个月的量，平时用不到三成，做活动的那几天可能会超过。\n要不要今晚就上线，还是等到周末人少的时候再切换？',
  notHere: 'commit 4f1c2ab is not in main yet',
  restore: '把测试数据库恢复到昨天的备份，再重跑导入',
  done: '首页现在 0.8 秒打开，原来是 2.4 秒。\n图片改成了按需载入，字体只留用得到的两种。\n要不要把同样的做法用到列表页？',
  plan: '1. 把登录表单拆成两步，先问邮箱\n2. 加上六位验证码，十分钟内有效\n3. 旧的密码登录留在“其他方式”里',
  weather: '天气小帮手',
  storm: '下午有雷阵雨',
  rain: '15:00 到 18:00，出门记得带伞。',
  note: '安装包已经传好，要你在商店后台按一次“提交审核”。',
  briefs: {
    ask: '有问题问你：新用户第一次登录，要用哪一种方式？',
    formats: '有问题问你：导出要先支持哪几种格式？',
    command: '想运行一条命令',
    write: '想改文件',
    plan: '计划写好了，等你审阅',
    session: '想另开一段对话：导出功能',
    merge: '做好了，等你同意合并',
    done: '要不要把同样的做法用到列表页？',
    signIn: '需要重新登录 Claude',
    moved: '沙箱搬好了',
    notMoved: '沙箱没有搬过去',
    notStarted: '在新位置没能启动',
    quota: '5 小时额度用完了，20:30 恢复',
    quotaCodexBack: 'Codex 的本周额度恢复了，可以继续使用，有 2 条消息还没有发送',
    quotaWorkspace: 'Codex：公司或工作区的上限到了',
    files: '能打开的文件快用完了',
    byHand: '已交给合并队列，结果要你来标记',
    notHere: '队列已合并，这台电脑还接不上',
    hidden: '需要你',
  },
};

const zhTW: SampleTexts = {
  lab: '實驗室',
  lead: '駕駛員',
  login: '登入頁改版',
  imports: '修復匯入',
  exports: '匯出功能',
  speed: '首頁載入速度',
  report: '每週報表',
  ask: '新使用者第一次登入，要用哪一種方式？',
  options: [
    { label: '信箱驗證碼', description: '不用記密碼，收信輸入六位數就能進去', isRecommended: true },
    { label: '通行密鑰', description: '最安全，但舊手機不支援' },
    { label: '繼續用密碼' },
  ],
  formats: '匯出要先支援哪幾種格式？',
  pdf: '排版要多花一天',
  keepButton: '要不要保留舊的匯出按鈕？',
  when: '什麼時候上線？',
  longAsk:
    '這次改動比原來想的大，先跟你說清楚再問。\n登入表單現在分成兩步：先問信箱，再收六位驗證碼。舊的密碼登入還在，放在「其他方式」裡。資料庫多了一張表，用來記驗證碼什麼時候過期，遷移大約要三分鐘，這段時間不能登入。我在測試環境跑過兩遍，新使用者和舊使用者都能進去，只有一種情況沒試：同一個信箱在兩台電腦上同時要驗證碼。\n另外，寄信用的是現在的服務商，每天最多一萬封，超過以後的驗證碼要等到隔天才會寄出去。照上個月的量，平時用不到三成，辦活動的那幾天可能會超過。\n要不要今晚就上線，還是等到週末人少的時候再切換？',
  notHere: 'commit 4f1c2ab is not in main yet',
  restore: '把測試資料庫還原到昨天的備份，再重跑匯入',
  done: '首頁現在 0.8 秒打開，原來是 2.4 秒。\n圖片改成了按需載入，字型只留用得到的兩種。\n要不要把同樣的做法用到列表頁？',
  plan: '1. 把登入表單拆成兩步，先問信箱\n2. 加上六位驗證碼，十分鐘內有效\n3. 舊的密碼登入留在「其他方式」裡',
  weather: '天氣小幫手',
  storm: '下午有雷陣雨',
  rain: '15:00 到 18:00，出門記得帶傘。',
  note: '安裝檔已經傳好，要你在商店後台按一次「送出審核」。',
  briefs: {
    ask: '有問題問你：新使用者第一次登入，要用哪一種方式？',
    formats: '有問題問你：匯出要先支援哪幾種格式？',
    command: '想執行一條指令',
    write: '想改檔案',
    plan: '計畫寫好了，等你審閱',
    session: '想另開一段對話：匯出功能',
    merge: '做好了，等你同意合併',
    done: '要不要把同樣的做法用到列表頁？',
    signIn: '需要重新登入 Claude',
    moved: '沙箱搬好了',
    notMoved: '沙箱沒有搬過去',
    notStarted: '在新位置沒能啟動',
    quota: '5 小時額度用完了，20:30 恢復',
    quotaCodexBack: 'Codex 的本週額度恢復了，可以繼續使用，有 2 則訊息還沒送出',
    quotaWorkspace: 'Codex：公司或工作區的上限到了',
    files: '能開的檔案快用完了',
    byHand: '已交給合併佇列，結果要你來標記',
    notHere: '佇列已合併，這台電腦還接不上',
    hidden: '需要你',
  },
};

const ja: SampleTexts = {
  lab: '実験室',
  lead: 'パイロット',
  login: 'ログイン画面の刷新',
  imports: 'インポートの修正',
  exports: '書き出し機能',
  speed: 'トップページの表示速度',
  report: '週次レポート',
  ask: '新しいユーザーの初回ログインには、どの方法を使いますか？',
  options: [
    {
      label: 'メールの認証コード',
      description: 'パスワード不要。届いた 6 桁を入力するだけです',
      isRecommended: true,
    },
    { label: 'パスキー', description: '最も安全ですが、古いスマートフォンでは使えません' },
    { label: 'パスワードのまま' },
  ],
  formats: '書き出しは、まずどの形式に対応しますか？',
  pdf: 'レイアウトにもう 1 日かかります',
  keepButton: '以前の書き出しボタンは残しますか？',
  when: 'いつ公開しますか？',
  longAsk:
    '今回の変更は当初の想定より大きいため、先に説明してからお聞きします。\nログインは 2 段階になりました。まずメールアドレスを尋ね、届いた 6 桁のコードを入力します。以前のパスワードは「ほかの方法」に残しています。コードの有効期限を記録する表を 1 つ追加したので、移行に約 3 分かかり、その間はログインできません。テスト環境で 2 回試し、新規の方も既存の方も入れました。同じアドレスで 2 台から同時にコードを求める場合だけは試していません。\nまた、メールの送信は 1 日 1 万通までです。超えた分は翌日に届きます。先月の量なら普段は 3 割に届きませんが、キャンペーン中は超えるかもしれません。\n今夜公開しますか、それとも人の少ない週末まで待ちますか？',
  notHere: 'commit 4f1c2ab is not in main yet',
  restore: 'テスト用データベースを昨日のバックアップに戻し、インポートをやり直します',
  done: 'トップページは 0.8 秒で開くようになりました（以前は 2.4 秒）。\n画像は必要なときに読み込み、フォントは使う 2 種類だけにしました。\n一覧ページにも同じ方法を使いますか？',
  plan: '1. ログインを 2 段階に分け、先にメールを尋ねる\n2. 6 桁の認証コードを追加（有効期限 10 分）\n3. 以前のパスワードは「ほかの方法」に残す',
  weather: 'お天気アシスタント',
  storm: '午後は雷雨です',
  rain: '15:00 から 18:00 まで。傘をお忘れなく。',
  note: 'パッケージのアップロードが済みました。ストアで「審査に提出」を押してください。',
  briefs: {
    ask: '質問があります：新しいユーザーの初回ログインには、どの方法を使いますか？',
    formats: '質問があります：書き出しは、まずどの形式に対応しますか？',
    command: 'コマンドの実行許可を待っています',
    write: 'ファイルの変更許可を待っています',
    plan: 'プランの確認を待っています',
    session: '別の会話を始める許可を待っています：書き出し機能',
    merge: '完成しました。取り込みの承認を待っています',
    done: '一覧ページにも同じ方法を使いますか？',
    signIn: 'Claude への再サインインが必要です',
    moved: 'サンドボックスの移動が終わりました',
    notMoved: 'サンドボックスを移動できませんでした',
    notStarted: '新しい場所で起動できませんでした',
    quota: '5 時間の利用枠を使い切りました。20:30 に回復します',
    quotaCodexBack: 'Codex の週間の利用枠が回復しました。2 件のメッセージはまだ送信していません',
    quotaWorkspace: 'Codex：上限に達しました（会社またはワークスペース）',
    files: '開けるファイル数が残りわずかです',
    byHand: 'マージキューに提出済み、結果の記録待ちです',
    notHere: 'キューではマージ済み、ここには取り込めません',
    hidden: 'あなたを待っています',
  },
};

const en: SampleTexts = {
  lab: 'Lab',
  lead: 'Pilot',
  login: 'Sign-in page',
  imports: 'Fix the import',
  exports: 'Export',
  speed: 'Home page speed',
  report: 'Weekly report',
  ask: 'How should new people sign in the first time?',
  options: [
    {
      label: 'A code by email',
      description: 'No password to remember: type the six digits from the mail',
      isRecommended: true,
    },
    { label: 'Passkey', description: 'The safest, but older phones can’t use it' },
    { label: 'Keep passwords' },
  ],
  formats: 'Which formats should export support first?',
  pdf: 'The layout takes another day',
  keepButton: 'Keep the old export button?',
  when: 'When should it go live?',
  longAsk:
    'This grew larger than we first thought, so here is what changed before I ask.\nSigning in now takes two steps: first the email address, then a six-digit code. The old password is still there, under “Other ways”. The database has one more table, for when each code runs out; moving to it takes about three minutes, and nobody can sign in meanwhile. I ran it twice on the test server, and both new and existing people got in. One case is untested: the same address asking for a code on two computers at once.\nMail goes out through the service we use today, ten thousand a day at most, and codes past that arrive the next day. Last month we used less than a third of it, but a campaign could go over.\nShould it go live tonight, or wait for the weekend, when fewer people are around?',
  notHere: 'commit 4f1c2ab is not in main yet',
  restore: 'Restores the test database to yesterday’s backup, then runs the import again',
  done: 'The home page opens in 0.8 seconds, down from 2.4.\nPictures load when they are needed, and only two fonts are left.\nDo the same for the list page?',
  plan: '1. Split sign-in in two steps, email first\n2. Add a six-digit code, good for ten minutes\n3. Keep the old password under “Other ways”',
  weather: 'Weather helper',
  storm: 'Thunderstorms this afternoon',
  rain: '3 PM to 6 PM. Take an umbrella.',
  note: 'The package is uploaded. It needs you to press “Submit for review” in the store.',
  briefs: {
    ask: 'has a question: How should new people sign in the first time?',
    formats: 'has a question: Which formats should export support first?',
    command: 'wants to run a command',
    write: 'wants to change files',
    plan: 'has a plan for you to review',
    session: 'wants to start another conversation: Export',
    merge: 'is ready to land, once you agree',
    done: 'Do the same for the list page?',
    signIn: 'needs to sign in to Claude again',
    moved: 'finished moving its sandbox',
    notMoved: 'couldn’t move its sandbox',
    notStarted: 'couldn’t start at the new location',
    quota: '5-hour limit reached, back at 20:30',
    quotaCodexBack: 'Codex weekly limit is back. 2 messages unsent',
    quotaWorkspace: 'Codex limit reached (company/workspace)',
    files: 'is almost out of open files',
    byHand: 'is in the merge queue: mark how it goes',
    notHere: 'was merged in the queue, but not taken in here yet',
    hidden: 'needs you',
  },
};

export const TEXTS: Record<Language, SampleTexts> = { 'zh-TW': zhTW, 'zh-CN': zhCN, ja, en };
