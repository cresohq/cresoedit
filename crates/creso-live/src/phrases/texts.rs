//! The sentences of every language.
//!
//! The voice hums or garbles some very short sentences, such as "Um momento.", so listen to a new one
//! with every voice.

/// What CresoEdit says in one language.
#[derive(Debug)]
pub(crate) struct Phrases {
    pub(crate) greeting: &'static str,
    /// Said instead of the greeting when the chat already works.
    pub(crate) already_working: &'static str,
    /// Said when the agent takes long, the first time.
    pub(crate) one_moment: &'static str,
    /// Said when it takes even longer.
    pub(super) still_working: &'static str,
    /// Said instead of that while the agent reads or searches.
    pub(super) reading: &'static str,
    /// The same while it changes files.
    pub(super) editing: &'static str,
    /// The same while it runs a command.
    pub(super) running: &'static str,
    /// Said instead of a code block.
    pub(crate) code: &'static str,
    /// Said instead of a table.
    pub(crate) table: &'static str,
    /// Said instead of a web address, within a sentence.
    pub(crate) link: &'static str,
    pub(crate) agent_failed: &'static str,
    /// Said when the chat did not react to what the user said.
    pub(crate) no_answer: &'static str,
    /// Said when a message waits until the agent has finished its work.
    pub(crate) queued: &'static str,
    /// Said when the agent finished its work without a word about it.
    pub(crate) finished: &'static str,
    /// Said after the user stopped the work.
    pub(crate) stopped: &'static str,
    /// Said instead of the rest of a long result.
    pub(crate) rest: &'static str,
    /// Ends the question about a request that needs a tap.
    pub(crate) needs_tap: &'static str,
    /// The same for one that can only be answered on the computer.
    pub(crate) needs_computer: &'static str,
    /// Begins the question about a plan.
    pub(super) has_plan: &'static str,
    /// The same for a permission.
    pub(super) wants_something: &'static str,
}

pub(super) const GERMAN: Phrases = Phrases {
    greeting: "Hallo, ich höre.",
    already_working: "Hallo, ich arbeite gerade noch. Ich sage Bescheid, wenn ich fertig bin.",
    one_moment: "Einen Moment.",
    still_working: "Ich bin noch dran.",
    reading: "Ich sehe mir gerade Dateien an.",
    editing: "Ich ändere gerade Dateien.",
    running: "Ich führe gerade einen Befehl aus.",
    code: "Den Code siehst du im Text.",
    table: "Die Tabelle siehst du im Text.",
    link: "Link",
    agent_failed: "Da ist etwas schiefgegangen. Die Meldung steht im Text.",
    no_answer: "Darauf habe ich keine Antwort bekommen. Frag mich bitte noch einmal.",
    queued: "Verstanden, das kommt als Nächstes dran.",
    finished: "Ich bin fertig. Alles Weitere steht im Text.",
    stopped: "Okay, ich habe die Arbeit gestoppt.",
    rest: "Den Rest kannst du im Text lesen.",
    needs_tap: "Dafür musst du auf dem Handy tippen.",
    needs_computer: "Das kannst du nur am Computer beantworten.",
    has_plan: "Ich habe einen Plan:",
    wants_something: "Ich möchte etwas tun:",
};

pub(super) const ENGLISH: Phrases = Phrases {
    greeting: "Hello, I'm listening.",
    already_working: "Hello, I'm still working. I'll tell you when I'm done.",
    one_moment: "One moment.",
    still_working: "I'm still on it.",
    reading: "I'm looking at files right now.",
    editing: "I'm changing files right now.",
    running: "I'm running a command right now.",
    code: "The code is in the text.",
    table: "The table is in the text.",
    link: "Link",
    agent_failed: "Something went wrong. The message is in the text.",
    no_answer: "I did not get an answer to that. Please ask me again.",
    queued: "Got it, I'll do that next.",
    finished: "I'm done. The details are in the text.",
    stopped: "Okay, I stopped the work.",
    rest: "You can read the rest in the text.",
    needs_tap: "You need to tap on the phone for that.",
    needs_computer: "You can only answer that on the computer.",
    has_plan: "I have a plan:",
    wants_something: "I want to do something:",
};

pub(super) const FRENCH: Phrases = Phrases {
    greeting: "Bonjour, je vous écoute.",
    already_working: "Bonjour, je travaille encore. Je vous préviens quand j'ai terminé.",
    one_moment: "Un instant, s'il vous plaît.",
    still_working: "J'y travaille encore.",
    reading: "Je suis en train de consulter des fichiers.",
    editing: "Je suis en train de modifier des fichiers.",
    running: "Je suis en train d'exécuter une commande.",
    code: "Le code est dans le texte.",
    table: "Le tableau est dans le texte.",
    link: "lien",
    agent_failed: "Un problème est survenu. Le message est dans le texte.",
    no_answer: "Je n'ai pas obtenu de réponse. Veuillez me reposer la question.",
    queued: "C'est noté, je m'en occupe juste après.",
    finished: "J'ai terminé. Les détails sont dans le texte.",
    stopped: "D'accord, j'ai arrêté le travail.",
    rest: "Vous pouvez lire la suite dans le texte.",
    needs_tap: "Pour cela, vous devez appuyer sur l'écran du téléphone.",
    needs_computer: "Vous ne pouvez y répondre que sur l'ordinateur.",
    has_plan: "J'ai un plan :",
    wants_something: "Je voudrais faire quelque chose :",
};

pub(super) const SPANISH: Phrases = Phrases {
    greeting: "Hola, te escucho.",
    already_working: "Hola, todavía estoy trabajando. Te aviso cuando termine.",
    one_moment: "Espera un momento, por favor.",
    still_working: "Sigo en ello.",
    reading: "Ahora mismo estoy mirando archivos.",
    editing: "Ahora mismo estoy cambiando archivos.",
    running: "Ahora mismo estoy ejecutando un comando.",
    code: "Puedes ver el código en el texto.",
    table: "Puedes ver la tabla en el texto.",
    link: "enlace",
    agent_failed: "Algo ha salido mal. El mensaje está en el texto.",
    no_answer: "No he recibido ninguna respuesta. Pregúntame otra vez, por favor.",
    queued: "Entendido, lo hago a continuación.",
    finished: "He terminado. Los detalles están en el texto.",
    stopped: "De acuerdo, he parado el trabajo.",
    rest: "Puedes leer el resto en el texto.",
    needs_tap: "Para eso tienes que tocar la pantalla del teléfono.",
    needs_computer: "Eso solo lo puedes responder en el ordenador.",
    has_plan: "Tengo un plan:",
    wants_something: "Quiero hacer algo:",
};

pub(super) const ITALIAN: Phrases = Phrases {
    greeting: "Ciao, ti ascolto.",
    already_working: "Ciao, sto ancora lavorando. Ti avviso quando ho finito.",
    one_moment: "Un momento.",
    still_working: "Ci sto ancora lavorando.",
    reading: "In questo momento sto guardando dei file.",
    editing: "In questo momento sto modificando dei file.",
    running: "In questo momento sto eseguendo un comando.",
    code: "Il codice è nel testo.",
    table: "La tabella è nel testo.",
    link: "link",
    agent_failed: "Qualcosa è andato storto. Il messaggio è nel testo.",
    no_answer: "Non ho ricevuto una risposta. Chiedimelo di nuovo, per favore.",
    queued: "Ho capito, lo faccio subito dopo.",
    finished: "Ho finito. I dettagli sono nel testo.",
    stopped: "Va bene, ho interrotto il lavoro.",
    rest: "Puoi leggere il resto nel testo.",
    needs_tap: "Per questo devi toccare lo schermo del telefono.",
    needs_computer: "A questo puoi rispondere solo sul computer.",
    has_plan: "Ho un piano:",
    wants_something: "Vorrei fare qualcosa:",
};

pub(super) const PORTUGUESE: Phrases = Phrases {
    greeting: "Olá, estou ouvindo.",
    already_working: "Olá, ainda estou trabalhando. Aviso você quando terminar.",
    one_moment: "Só um momento, por favor.",
    still_working: "Ainda estou trabalhando nisso.",
    reading: "Agora estou olhando alguns arquivos.",
    editing: "Agora estou alterando alguns arquivos.",
    running: "Agora estou executando um comando.",
    code: "Você pode ver o código no texto.",
    table: "Você pode ver a tabela no texto.",
    link: "link",
    agent_failed: "Algo deu errado. A mensagem está no texto.",
    no_answer: "Não recebi uma resposta. Pergunte de novo, por favor.",
    queued: "Entendi, faço isso logo em seguida.",
    finished: "Terminei. Os detalhes estão no texto.",
    stopped: "Certo, parei o trabalho.",
    rest: "Você pode ler o resto no texto.",
    needs_tap: "Para isso, você precisa tocar na tela do telefone.",
    needs_computer: "Você só pode responder a isso no computador.",
    has_plan: "Tenho um plano:",
    wants_something: "Quero fazer uma coisa:",
};

pub(super) const RUSSIAN: Phrases = Phrases {
    greeting: "Здравствуйте, я слушаю.",
    already_working: "Здравствуйте, я ещё работаю. Я сообщу, когда закончу.",
    one_moment: "Одну минуту.",
    still_working: "Я ещё работаю над этим.",
    reading: "Сейчас я просматриваю файлы.",
    editing: "Сейчас я изменяю файлы.",
    running: "Сейчас я выполняю команду.",
    code: "Код показан в тексте.",
    table: "Таблица показана в тексте.",
    link: "ссылка",
    agent_failed: "Что-то пошло не так. Сообщение показано в тексте.",
    no_answer: "Ответа нет. Пожалуйста, спросите ещё раз.",
    queued: "Понятно, займусь этим сразу после.",
    finished: "Всё готово. Подробности показаны в тексте.",
    stopped: "Хорошо, работа остановлена.",
    rest: "Остальное можно прочитать в тексте.",
    needs_tap: "Для этого нужно нажать кнопку на телефоне.",
    needs_computer: "На это можно ответить только на компьютере.",
    has_plan: "У меня есть план:",
    wants_something: "Я хочу кое-что сделать:",
};

pub(super) const CHINESE: Phrases = Phrases {
    greeting: "你好，我在听。",
    already_working: "你好，我还在处理。完成后我会告诉你。",
    one_moment: "请稍等。",
    still_working: "我还在处理。",
    reading: "我正在查看文件。",
    editing: "我正在修改文件。",
    running: "我正在运行一条命令。",
    code: "代码内容在文字记录中。",
    table: "表格内容在文字记录中。",
    link: "链接",
    agent_failed: "出了点问题。详细信息在文字记录中。",
    no_answer: "我没有得到回答。请再问一次。",
    queued: "明白了，我接下来就处理。",
    finished: "我已经完成了。详细内容在文字记录中。",
    stopped: "好的，我已经停止工作。",
    rest: "其余内容可以在文字记录中查看。",
    needs_tap: "这需要你在手机上点按。",
    needs_computer: "这个只能在电脑上回答。",
    has_plan: "我有一个计划：",
    wants_something: "我想执行一项操作：",
};

pub(super) const JAPANESE: Phrases = Phrases {
    greeting: "こんにちは。どうぞお話しください。",
    already_working: "こんにちは。まだ作業中です。終わったらお知らせします。",
    one_moment: "少々お待ちください。",
    still_working: "まだ作業中です。",
    reading: "今、ファイルを確認しています。",
    editing: "今、ファイルを変更しています。",
    running: "今、コマンドを実行しています。",
    code: "コードはテキストに表示されています。",
    table: "テーブルはテキストに表示されています。",
    link: "リンク",
    agent_failed: "問題が発生しました。メッセージはテキストに表示されています。",
    no_answer: "回答が得られませんでした。もう一度聞いてください。",
    queued: "わかりました。次に取りかかります。",
    finished: "作業が終わりました。詳しくはテキストをご覧ください。",
    stopped: "わかりました。作業を止めました。",
    rest: "続きはテキストで読むことができます。",
    needs_tap: "これにはスマートフォンでのタップが必要です。",
    needs_computer: "これはパソコンでしか回答できません。",
    has_plan: "計画があります：",
    wants_something: "操作の許可が必要です：",
};

pub(super) const KOREAN: Phrases = Phrases {
    greeting: "안녕하세요, 듣고 있어요.",
    already_working: "안녕하세요, 아직 작업 중이에요. 끝나면 알려 드릴게요.",
    one_moment: "잠시만요.",
    still_working: "아직 작업 중이에요.",
    reading: "지금 파일을 살펴보고 있어요.",
    editing: "지금 파일을 수정하고 있어요.",
    running: "지금 명령을 실행하고 있어요.",
    code: "코드는 텍스트에 있어요.",
    table: "표는 텍스트에 있어요.",
    link: "링크",
    agent_failed: "문제가 생겼어요. 메시지는 텍스트에 있어요.",
    no_answer: "답을 받지 못했어요. 다시 한번 물어봐 주세요.",
    queued: "알겠어요, 바로 다음에 할게요.",
    finished: "작업이 끝났어요. 자세한 내용은 텍스트에 있어요.",
    stopped: "네, 작업을 멈췄어요.",
    rest: "나머지는 텍스트에서 읽을 수 있어요.",
    needs_tap: "이건 휴대폰에서 탭해 주셔야 해요.",
    needs_computer: "이건 컴퓨터에서만 답할 수 있어요.",
    has_plan: "계획이 있어요:",
    wants_something: "작업 허가가 필요해요:",
};
