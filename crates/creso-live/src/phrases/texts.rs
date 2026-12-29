//! The sentences of every language.
//!
//! The voice hums or garbles some very short sentences, such as "Um momento.", so listen to a new one
//! with every voice.

/// What CresoEdit says in one language.
#[derive(Debug)]
pub(crate) struct Phrases {
    pub(crate) greeting: &'static str,
    /// Said when the agent takes long, the first time.
    pub(super) one_moment: &'static str,
    /// Said when it takes even longer.
    pub(super) still_working: &'static str,
    /// Said instead of a code block.
    pub(crate) code: &'static str,
    /// Said instead of a table.
    pub(crate) table: &'static str,
    /// Said instead of a web address, within a sentence.
    pub(crate) link: &'static str,
    pub(crate) agent_failed: &'static str,
    /// Said when the agent ended its turn without an answer.
    pub(crate) no_answer: &'static str,
    /// Ends the question about a request that needs a tap.
    pub(super) needs_tap: &'static str,
    /// The same for one that can only be answered on the computer.
    pub(super) needs_computer: &'static str,
    /// Begins the question about a plan, from the names of the chat and its project.
    pub(super) has_plan: fn(&str, &str) -> String,
    /// The same for a permission.
    pub(super) wants_something: fn(&str, &str) -> String,
}

pub(super) const GERMAN: Phrases = Phrases {
    greeting: "Hallo, ich höre.",
    one_moment: "Einen Moment.",
    still_working: "Ich bin noch dran.",
    code: "Den Code siehst du im Text.",
    table: "Die Tabelle siehst du im Text.",
    link: "Link",
    agent_failed: "Da ist etwas schiefgegangen. Die Meldung steht im Text.",
    no_answer: "Darauf habe ich keine Antwort bekommen. Frag mich bitte noch einmal.",
    needs_tap: "Dafür musst du auf dem Handy tippen.",
    needs_computer: "Das kannst du nur am Computer beantworten.",
    has_plan: |chat, project| format!("Der Chat {chat} in {project} hat einen Plan:"),
    wants_something: |chat, project| format!("Der Chat {chat} in {project} möchte etwas tun:"),
};

pub(super) const ENGLISH: Phrases = Phrases {
    greeting: "Hello, I'm listening.",
    one_moment: "One moment.",
    still_working: "I'm still on it.",
    code: "The code is in the text.",
    table: "The table is in the text.",
    link: "Link",
    agent_failed: "Something went wrong. The message is in the text.",
    no_answer: "I did not get an answer to that. Please ask me again.",
    needs_tap: "You need to tap on the phone for that.",
    needs_computer: "You can only answer that on the computer.",
    has_plan: |chat, project| format!("The chat {chat} in {project} has a plan:"),
    wants_something: |chat, project| format!("The chat {chat} in {project} wants to do something:"),
};

pub(super) const FRENCH: Phrases = Phrases {
    greeting: "Bonjour, je vous écoute.",
    one_moment: "Un instant, s'il vous plaît.",
    still_working: "J'y travaille encore.",
    code: "Le code est dans le texte.",
    table: "Le tableau est dans le texte.",
    link: "lien",
    agent_failed: "Un problème est survenu. Le message est dans le texte.",
    no_answer: "Je n'ai pas obtenu de réponse. Veuillez me reposer la question.",
    needs_tap: "Pour cela, vous devez appuyer sur l'écran du téléphone.",
    needs_computer: "Vous ne pouvez y répondre que sur l'ordinateur.",
    // "Chat" would be a cat.
    has_plan: |chat, project| format!("La discussion {chat} dans {project} a un plan :"),
    wants_something: |chat, project| {
        format!("La discussion {chat} dans {project} veut faire quelque chose :")
    },
};

pub(super) const SPANISH: Phrases = Phrases {
    greeting: "Hola, te escucho.",
    one_moment: "Espera un momento, por favor.",
    still_working: "Sigo en ello.",
    code: "Puedes ver el código en el texto.",
    table: "Puedes ver la tabla en el texto.",
    link: "enlace",
    agent_failed: "Algo ha salido mal. El mensaje está en el texto.",
    no_answer: "No he recibido ninguna respuesta. Pregúntame otra vez, por favor.",
    needs_tap: "Para eso tienes que tocar la pantalla del teléfono.",
    needs_computer: "Eso solo lo puedes responder en el ordenador.",
    has_plan: |chat, project| format!("El chat {chat} en {project} tiene un plan:"),
    wants_something: |chat, project| format!("El chat {chat} en {project} quiere hacer algo:"),
};

pub(super) const ITALIAN: Phrases = Phrases {
    greeting: "Ciao, ti ascolto.",
    one_moment: "Un momento.",
    still_working: "Ci sto ancora lavorando.",
    code: "Il codice è nel testo.",
    table: "La tabella è nel testo.",
    link: "link",
    agent_failed: "Qualcosa è andato storto. Il messaggio è nel testo.",
    no_answer: "Non ho ricevuto una risposta. Chiedimelo di nuovo, per favore.",
    needs_tap: "Per questo devi toccare lo schermo del telefono.",
    needs_computer: "A questo puoi rispondere solo sul computer.",
    has_plan: |chat, project| format!("La chat {chat} in {project} ha un piano:"),
    wants_something: |chat, project| format!("La chat {chat} in {project} vuole fare qualcosa:"),
};

pub(super) const PORTUGUESE: Phrases = Phrases {
    greeting: "Olá, estou ouvindo.",
    one_moment: "Só um momento, por favor.",
    still_working: "Ainda estou trabalhando nisso.",
    code: "Você pode ver o código no texto.",
    table: "Você pode ver a tabela no texto.",
    link: "link",
    agent_failed: "Algo deu errado. A mensagem está no texto.",
    no_answer: "Não recebi uma resposta. Pergunte de novo, por favor.",
    needs_tap: "Para isso, você precisa tocar na tela do telefone.",
    needs_computer: "Você só pode responder a isso no computador.",
    has_plan: |chat, project| format!("O chat {chat} em {project} tem um plano:"),
    wants_something: |chat, project| format!("O chat {chat} em {project} quer fazer algo:"),
};

pub(super) const RUSSIAN: Phrases = Phrases {
    greeting: "Здравствуйте, я слушаю.",
    one_moment: "Одну минуту.",
    still_working: "Я ещё работаю над этим.",
    code: "Код показан в тексте.",
    table: "Таблица показана в тексте.",
    link: "ссылка",
    agent_failed: "Что-то пошло не так. Сообщение показано в тексте.",
    no_answer: "Ответа нет. Пожалуйста, спросите ещё раз.",
    needs_tap: "Для этого нужно нажать кнопку на телефоне.",
    needs_computer: "На это можно ответить только на компьютере.",
    has_plan: |chat, project| format!("У чата {chat} в проекте {project} есть план:"),
    wants_something: |chat, project| {
        format!("Чат {chat} в проекте {project} хочет что-то сделать:")
    },
};

pub(super) const CHINESE: Phrases = Phrases {
    greeting: "你好，我在听。",
    one_moment: "请稍等。",
    still_working: "我还在处理。",
    code: "代码内容在文字记录中。",
    table: "表格内容在文字记录中。",
    link: "链接",
    agent_failed: "出了点问题。详细信息在文字记录中。",
    no_answer: "我没有得到回答。请再问一次。",
    needs_tap: "这需要你在手机上点按。",
    needs_computer: "这个只能在电脑上回答。",
    has_plan: |chat, project| format!("项目 {project} 中的聊天 {chat} 有一个计划："),
    wants_something: |chat, project| format!("项目 {project} 中的聊天 {chat} 想执行一项操作："),
};

pub(super) const JAPANESE: Phrases = Phrases {
    greeting: "こんにちは。どうぞお話しください。",
    one_moment: "少々お待ちください。",
    still_working: "まだ作業中です。",
    code: "コードはテキストに表示されています。",
    table: "テーブルはテキストに表示されています。",
    link: "リンク",
    agent_failed: "問題が発生しました。メッセージはテキストに表示されています。",
    no_answer: "回答が得られませんでした。もう一度聞いてください。",
    needs_tap: "これにはスマートフォンでのタップが必要です。",
    needs_computer: "これはパソコンでしか回答できません。",
    has_plan: |chat, project| {
        format!("プロジェクト {project} のチャット {chat} に計画があります：")
    },
    wants_something: |chat, project| {
        format!("プロジェクト {project} のチャット {chat} が操作の許可を求めています：")
    },
};

pub(super) const KOREAN: Phrases = Phrases {
    greeting: "안녕하세요, 듣고 있어요.",
    one_moment: "잠시만요.",
    still_working: "아직 작업 중이에요.",
    code: "코드는 텍스트에 있어요.",
    table: "표는 텍스트에 있어요.",
    link: "링크",
    agent_failed: "문제가 생겼어요. 메시지는 텍스트에 있어요.",
    no_answer: "답을 받지 못했어요. 다시 한번 물어봐 주세요.",
    needs_tap: "이건 휴대폰에서 탭해 주셔야 해요.",
    needs_computer: "이건 컴퓨터에서만 답할 수 있어요.",
    has_plan: |chat, project| format!("{project} 프로젝트의 {chat} 채팅에 계획이 있어요:"),
    wants_something: |chat, project| {
        format!("{project} 프로젝트의 {chat} 채팅이 작업 허가를 요청해요:")
    },
};
