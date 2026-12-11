// The built-in styles' shipped texts, copied from cm-model
// (`crates/cm-model/src/preferences/voice/styles/<id>.<language>.md`); a test there
// (`the_mock_app_carries_the_same_texts`) checks that the copies still match.
import type { Language } from '../types';

export const SHIPPED_STYLE_TEXTS: Readonly<
  Record<'prompt' | 'light', Readonly<Record<Language, string>>>
> = {
  prompt: {
    en: "Turn the speech into a clear prompt for an AI coding agent, ready to send as it is.\n\n- Open with one or two sentences that state the goal.\n- If the speaker gave background (the project, files, error messages, what was already tried), follow with it as a short paragraph.\n- List the concrete requirements or steps as a numbered or bulleted list, in the order the speaker meant them.\n- Close with the constraints the speaker named (what must not change, limits, how to check the result), if any.\n- Use Markdown sparingly: lists, and `inline code` for code, commands, file paths and identifiers. No headings.\n- A short, single request stays one or two plain sentences; don't inflate it into sections.\n- Write it as the speaker's own instructions to the agent. Never add requirements, steps, background or details the speaker did not say.",
    'zh-TW':
      '把這段口述整理成清楚的提示詞，交給 AI 程式設計代理，可以直接送出。\n\n- 開頭用一兩句話說明目標。\n- 說話的人有交代背景（專案、檔案、錯誤訊息、已經試過的做法）時，接著用一小段寫出來。\n- 具體的要求或步驟寫成編號或項目清單，照說話的人想要的順序。\n- 最後列出說話的人提到的限制（哪些不能改、範圍、怎麼確認結果），沒有就省略。\n- Markdown 適可而止：只用清單，以及用 `行內程式碼` 標出程式碼、指令、檔案路徑與識別字。不要用標題。\n- 簡短的單一要求就維持一兩句話，不要硬拆成好幾段。\n- 寫成說話的人對代理下的指示。絕不加入說話的人沒說的要求、步驟、背景或細節。',
    'zh-CN':
      '把这段口述整理成清晰的提示词，交给 AI 编程智能体，可以直接发送。\n\n- 开头用一两句话说明目标。\n- 说话人交代了背景（项目、文件、错误信息、已经尝试过的做法）时，接着用一小段写出来。\n- 具体的要求或步骤写成编号或项目列表，按说话人想要的顺序。\n- 最后列出说话人提到的限制（哪些不能改、范围、怎么确认结果），没有就省略。\n- Markdown 适可而止：只用列表，以及用 `行内代码` 标出代码、命令、文件路径和标识符。不要用标题。\n- 简短的单一要求就保持一两句话，不要硬拆成好几段。\n- 写成说话人对智能体下达的指示。绝不加入说话人没说的要求、步骤、背景或细节。',
    ja: 'この口述を、AI コーディングエージェントにそのまま送れる明確なプロンプトに整えてください。\n\n- 冒頭の 1〜2 文で目的を述べる。\n- 話し手が背景（プロジェクト、ファイル、エラーメッセージ、すでに試したこと）を述べていれば、続けて短い段落にまとめる。\n- 具体的な要件や手順は、話し手の意図した順序で、番号付きリストまたは箇条書きにする。\n- 最後に、話し手が挙げた制約（変えてはいけないもの、範囲、結果の確かめ方）があれば書く。なければ省く。\n- Markdown は控えめに：リストと、コード・コマンド・ファイルパス・識別子を示す `インラインコード` だけを使う。見出しは使わない。\n- 短い単発の依頼は 1〜2 文のままにし、無理に節に分けない。\n- 話し手からエージェントへの指示として書く。話し手が言っていない要件、手順、背景、詳細は決して加えない。',
  },
  light: {
    en: "Lightly clean up the speech into well-written text.\n\n- Keep the speaker's wording, tone and order of ideas; fix only what makes it hard to read.\n- Add punctuation and paragraph breaks where they help.\n- Don't restructure it into lists or sections, don't summarize it, and don't add anything.",
    'zh-TW':
      '把這段口述稍微整理成通順的文字。\n\n- 盡量保留說話的人的用詞、語氣與想法的順序，只修正影響閱讀的地方。\n- 在有幫助的地方加上標點與分段。\n- 不要改寫成清單或分節，不要摘要，也不要加入任何內容。',
    'zh-CN':
      '把这段口述稍微整理成通顺的文字。\n\n- 尽量保留说话人的用词、语气和想法的顺序，只修正影响阅读的地方。\n- 在有帮助的地方加上标点和分段。\n- 不要改写成列表或分节，不要摘要，也不要加入任何内容。',
    ja: 'この口述を、読みやすい文章に軽く整えてください。\n\n- 話し手の言葉づかい、口調、考えの順序はできるだけそのままにし、読みにくいところだけを直す。\n- 必要なところに句読点と段落の区切りを入れる。\n- リストや節に作り変えたり、要約したり、何かを付け加えたりしない。',
  },
};
