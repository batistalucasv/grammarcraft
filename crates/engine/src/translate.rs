use grammarcraft_core::{Document, TextSpan, TranslationResult};

use crate::{CmdError, Session};

#[derive(Clone, Copy)]
struct PhraseEntry {
    pt: &'static str,
    en: &'static str,
    es: &'static str,
}

const PHRASEBOOK: &[PhraseEntry] = &[
    PhraseEntry {
        pt: "olá, bom dia",
        en: "hello, good morning",
        es: "hola, buenos días",
    },
    PhraseEntry {
        pt: "olá, boa tarde",
        en: "hello, good afternoon",
        es: "hola, buenas tardes",
    },
    PhraseEntry {
        pt: "olá, boa noite",
        en: "hello, good evening",
        es: "hola, buenas noches",
    },
    PhraseEntry {
        pt: "bom dia",
        en: "good morning",
        es: "buenos días",
    },
    PhraseEntry {
        pt: "boa tarde",
        en: "good afternoon",
        es: "buenas tardes",
    },
    PhraseEntry {
        pt: "boa noite",
        en: "good evening",
        es: "buenas noches",
    },
    PhraseEntry {
        pt: "muito obrigado",
        en: "thank you very much",
        es: "muchas gracias",
    },
    PhraseEntry {
        pt: "muito obrigada",
        en: "thank you very much",
        es: "muchas gracias",
    },
    PhraseEntry {
        pt: "obrigado",
        en: "thank you",
        es: "gracias",
    },
    PhraseEntry {
        pt: "obrigada",
        en: "thank you",
        es: "gracias",
    },
    PhraseEntry {
        pt: "por favor",
        en: "please",
        es: "por favor",
    },
    PhraseEntry {
        pt: "bom trabalho",
        en: "good job",
        es: "buen trabajo",
    },
    PhraseEntry {
        pt: "tudo bem",
        en: "how are you",
        es: "cómo estás",
    },
    PhraseEntry {
        pt: "de nada",
        en: "you're welcome",
        es: "de nada",
    },
    PhraseEntry {
        pt: "com licença",
        en: "excuse me",
        es: "con permiso",
    },
    PhraseEntry {
        pt: "até logo",
        en: "see you soon",
        es: "hasta luego",
    },
    PhraseEntry {
        pt: "olá",
        en: "hello",
        es: "hola",
    },
    PhraseEntry {
        pt: "tchau",
        en: "goodbye",
        es: "adiós",
    },
    // Workplace and writing phrases across PT-BR, EN, and ES.
    PhraseEntry {
        pt: "bom dia a todos",
        en: "good morning everyone",
        es: "buenos días a todos",
    },
    PhraseEntry {
        pt: "boa tarde a todos",
        en: "good afternoon everyone",
        es: "buenas tardes a todos",
    },
    PhraseEntry {
        pt: "vamos começar a reunião",
        en: "let's start the meeting",
        es: "empecemos la reunión",
    },
    PhraseEntry {
        pt: "podemos agendar uma reunião",
        en: "can we schedule a meeting",
        es: "podemos programar una reunión",
    },
    PhraseEntry {
        pt: "a reunião foi adiada",
        en: "the meeting was postponed",
        es: "la reunión fue pospuesta",
    },
    PhraseEntry {
        pt: "obrigado pelo feedback",
        en: "thank you for the feedback",
        es: "gracias por los comentarios",
    },
    PhraseEntry {
        pt: "obrigada pelo feedback",
        en: "thank you for the feedback",
        es: "gracias por los comentarios",
    },
    PhraseEntry {
        pt: "agradeço a atenção",
        en: "thank you for your attention",
        es: "agradezco su atención",
    },
    PhraseEntry {
        pt: "por favor, revise o documento",
        en: "please review the document",
        es: "por favor, revise el documento",
    },
    PhraseEntry {
        pt: "revise o texto antes de enviar",
        en: "review the text before sending",
        es: "revise el texto antes de enviar",
    },
    PhraseEntry {
        pt: "segue o relatório em anexo",
        en: "please find the attached report",
        es: "adjunto el informe",
    },
    PhraseEntry {
        pt: "enviei o documento por e-mail",
        en: "I sent the document by email",
        es: "envié el documento por correo",
    },
    PhraseEntry {
        pt: "precisamos atualizar o documento",
        en: "we need to update the document",
        es: "necesitamos actualizar el documento",
    },
    PhraseEntry {
        pt: "o prazo é amanhã",
        en: "the deadline is tomorrow",
        es: "la fecha límite es mañana",
    },
    PhraseEntry {
        pt: "preciso de mais tempo",
        en: "I need more time",
        es: "necesito más tiempo",
    },
    PhraseEntry {
        pt: "concordo com a proposta",
        en: "I agree with the proposal",
        es: "estoy de acuerdo con la propuesta",
    },
    PhraseEntry {
        pt: "podemos melhorar este parágrafo",
        en: "we can improve this paragraph",
        es: "podemos mejorar este párrafo",
    },
    PhraseEntry {
        pt: "esta frase está muito longa",
        en: "this sentence is too long",
        es: "esta oración es demasiado larga",
    },
    PhraseEntry {
        pt: "vamos simplificar esta seção",
        en: "let's simplify this section",
        es: "simplifiquemos esta sección",
    },
    PhraseEntry {
        pt: "em conclusão",
        en: "in conclusion",
        es: "en conclusión",
    },
    PhraseEntry {
        pt: "para resumir",
        en: "to summarize",
        es: "para resumir",
    },
    PhraseEntry {
        pt: "em resumo",
        en: "in summary",
        es: "en resumen",
    },
    PhraseEntry {
        pt: "por outro lado",
        en: "on the other hand",
        es: "por otro lado",
    },
    PhraseEntry {
        pt: "além disso",
        en: "furthermore",
        es: "además",
    },
    PhraseEntry {
        pt: "no entanto",
        en: "however",
        es: "sin embargo",
    },
    PhraseEntry {
        pt: "portanto",
        en: "therefore",
        es: "por lo tanto",
    },
    PhraseEntry {
        pt: "sem dúvida",
        en: "without a doubt",
        es: "sin duda",
    },
    PhraseEntry {
        pt: "fico à disposição",
        en: "I remain at your disposal",
        es: "quedo a su disposición",
    },
    PhraseEntry {
        pt: "aguardo seu retorno",
        en: "I look forward to your reply",
        es: "espero su respuesta",
    },
    PhraseEntry {
        pt: "ótimo trabalho",
        en: "great work",
        es: "excelente trabajo",
    },
    PhraseEntry {
        pt: "excelente apresentação",
        en: "excellent presentation",
        es: "excelente presentación",
    },
    PhraseEntry {
        pt: "estou trabalhando nisso",
        en: "I am working on it",
        es: "estoy trabajando en ello",
    },
    PhraseEntry {
        pt: "tudo está pronto",
        en: "everything is ready",
        es: "todo está listo",
    },
    PhraseEntry {
        pt: "vamos revisar juntos",
        en: "let's review together",
        es: "revisemos juntos",
    },
    PhraseEntry {
        pt: "de acordo com",
        en: "according to",
        es: "de acuerdo con",
    },
    PhraseEntry {
        pt: "em relação a",
        en: "regarding",
        es: "con respecto a",
    },
    PhraseEntry {
        pt: "a partir de",
        en: "starting from",
        es: "a partir de",
    },
    PhraseEntry {
        pt: "antes de",
        en: "before",
        es: "antes de",
    },
    PhraseEntry {
        pt: "depois de",
        en: "after",
        es: "después de",
    },
    PhraseEntry {
        pt: "para concluir",
        en: "to conclude",
        es: "para concluir",
    },
    PhraseEntry {
        pt: "por exemplo",
        en: "for example",
        es: "por ejemplo",
    },
    PhraseEntry {
        pt: "em resumo",
        en: "in summary",
        es: "en resumen",
    },
    PhraseEntry {
        pt: "por outro lado",
        en: "on the other hand",
        es: "por otro lado",
    },
    PhraseEntry {
        pt: "como resultado",
        en: "as a result",
        es: "como resultado",
    },
    PhraseEntry {
        pt: "além disso",
        en: "in addition",
        es: "además",
    },
    PhraseEntry {
        pt: "neste documento",
        en: "in this document",
        es: "en este documento",
    },
    PhraseEntry {
        pt: "preciso de ajuda",
        en: "I need help",
        es: "necesito ayuda",
    },
    PhraseEntry {
        pt: "obrigado pela ajuda",
        en: "thank you for your help",
        es: "gracias por tu ayuda",
    },
    PhraseEntry {
        pt: "sem problema",
        en: "no problem",
        es: "sin problema",
    },
    PhraseEntry {
        pt: "faz sentido",
        en: "it makes sense",
        es: "tiene sentido",
    },
    PhraseEntry {
        pt: "está correto",
        en: "it is correct",
        es: "es correcto",
    },
    PhraseEntry {
        pt: "vamos começar",
        en: "let's get started",
        es: "empecemos",
    },
    PhraseEntry {
        pt: "eu preciso",
        en: "I need",
        es: "necesito",
    },
    PhraseEntry {
        pt: "nós precisamos",
        en: "we need",
        es: "necesitamos",
    },
    PhraseEntry {
        pt: "você pode",
        en: "you can",
        es: "puedes",
    },
    PhraseEntry {
        pt: "eu concordo",
        en: "I agree",
        es: "estoy de acuerdo",
    },
    PhraseEntry {
        pt: "não posso",
        en: "I cannot",
        es: "no puedo",
    },
    PhraseEntry {
        pt: "vamos agendar",
        en: "let's schedule",
        es: "programemos",
    },
    PhraseEntry {
        pt: "segue em anexo",
        en: "please find attached",
        es: "adjunto",
    },
    PhraseEntry {
        pt: "por favor, me avise",
        en: "please let me know",
        es: "por favor, avísame",
    },
    PhraseEntry {
        pt: "fico à disposição",
        en: "I remain at your disposal",
        es: "quedo a tu disposición",
    },
    PhraseEntry {
        pt: "tudo bem",
        en: "all good",
        es: "todo bien",
    },
    PhraseEntry {
        pt: "sem dúvida",
        en: "without a doubt",
        es: "sin duda",
    },
    PhraseEntry {
        pt: "ao contrário",
        en: "on the contrary",
        es: "al contrario",
    },
    PhraseEntry {
        pt: "em geral",
        en: "in general",
        es: "en general",
    },
    PhraseEntry {
        pt: "na verdade",
        en: "actually",
        es: "en realidad",
    },
    PhraseEntry {
        pt: "acima de tudo",
        en: "above all",
        es: "sobre todo",
    },
];

const WORD_LEXICON: &[PhraseEntry] = &[
    // Articles & determiners
    PhraseEntry {
        pt: "o",
        en: "the",
        es: "el",
    },
    PhraseEntry {
        pt: "a",
        en: "the",
        es: "la",
    },
    PhraseEntry {
        pt: "os",
        en: "the",
        es: "los",
    },
    PhraseEntry {
        pt: "as",
        en: "the",
        es: "las",
    },
    PhraseEntry {
        pt: "um",
        en: "a",
        es: "un",
    },
    PhraseEntry {
        pt: "uma",
        en: "a",
        es: "una",
    },
    PhraseEntry {
        pt: "este",
        en: "this",
        es: "este",
    },
    PhraseEntry {
        pt: "esta",
        en: "this",
        es: "esta",
    },
    PhraseEntry {
        pt: "esse",
        en: "that",
        es: "ese",
    },
    PhraseEntry {
        pt: "essa",
        en: "that",
        es: "esa",
    },
    PhraseEntry {
        pt: "meu",
        en: "my",
        es: "mi",
    },
    PhraseEntry {
        pt: "minha",
        en: "my",
        es: "mi",
    },
    PhraseEntry {
        pt: "nosso",
        en: "our",
        es: "nuestro",
    },
    PhraseEntry {
        pt: "nossa",
        en: "our",
        es: "nuestra",
    },
    PhraseEntry {
        pt: "seu",
        en: "your",
        es: "su",
    },
    PhraseEntry {
        pt: "sua",
        en: "your",
        es: "su",
    },
    PhraseEntry {
        pt: "todos",
        en: "all",
        es: "todos",
    },
    PhraseEntry {
        pt: "todas",
        en: "all",
        es: "todas",
    },
    PhraseEntry {
        pt: "cada",
        en: "each",
        es: "cada",
    },
    PhraseEntry {
        pt: "muito",
        en: "very",
        es: "muy",
    },
    PhraseEntry {
        pt: "mais",
        en: "more",
        es: "más",
    },
    PhraseEntry {
        pt: "menos",
        en: "less",
        es: "menos",
    },
    // Pronouns
    PhraseEntry {
        pt: "eu",
        en: "I",
        es: "yo",
    },
    PhraseEntry {
        pt: "você",
        en: "you",
        es: "usted",
    },
    PhraseEntry {
        pt: "ele",
        en: "he",
        es: "él",
    },
    PhraseEntry {
        pt: "ela",
        en: "she",
        es: "ella",
    },
    PhraseEntry {
        pt: "nós",
        en: "we",
        es: "nosotros",
    },
    PhraseEntry {
        pt: "eles",
        en: "they",
        es: "ellos",
    },
    PhraseEntry {
        pt: "elas",
        en: "they",
        es: "ellas",
    },
    PhraseEntry {
        pt: "isso",
        en: "this",
        es: "eso",
    },
    PhraseEntry {
        pt: "isto",
        en: "this",
        es: "esto",
    },
    PhraseEntry {
        pt: "tudo",
        en: "everything",
        es: "todo",
    },
    PhraseEntry {
        pt: "nada",
        en: "nothing",
        es: "nada",
    },
    // Prepositions, conjunctions & adverbs
    PhraseEntry {
        pt: "e",
        en: "and",
        es: "y",
    },
    PhraseEntry {
        pt: "ou",
        en: "or",
        es: "o",
    },
    PhraseEntry {
        pt: "mas",
        en: "but",
        es: "pero",
    },
    PhraseEntry {
        pt: "porque",
        en: "because",
        es: "porque",
    },
    PhraseEntry {
        pt: "se",
        en: "if",
        es: "si",
    },
    PhraseEntry {
        pt: "quando",
        en: "when",
        es: "cuando",
    },
    PhraseEntry {
        pt: "onde",
        en: "where",
        es: "donde",
    },
    PhraseEntry {
        pt: "como",
        en: "how",
        es: "como",
    },
    PhraseEntry {
        pt: "com",
        en: "with",
        es: "con",
    },
    PhraseEntry {
        pt: "sem",
        en: "without",
        es: "sin",
    },
    PhraseEntry {
        pt: "em",
        en: "in",
        es: "en",
    },
    PhraseEntry {
        pt: "para",
        en: "for",
        es: "para",
    },
    PhraseEntry {
        pt: "por",
        en: "by",
        es: "por",
    },
    PhraseEntry {
        pt: "de",
        en: "of",
        es: "de",
    },
    PhraseEntry {
        pt: "entre",
        en: "between",
        es: "entre",
    },
    PhraseEntry {
        pt: "sobre",
        en: "about",
        es: "sobre",
    },
    PhraseEntry {
        pt: "após",
        en: "after",
        es: "después",
    },
    PhraseEntry {
        pt: "antes",
        en: "before",
        es: "antes",
    },
    PhraseEntry {
        pt: "durante",
        en: "during",
        es: "durante",
    },
    PhraseEntry {
        pt: "até",
        en: "until",
        es: "hasta",
    },
    PhraseEntry {
        pt: "também",
        en: "also",
        es: "también",
    },
    PhraseEntry {
        pt: "não",
        en: "not",
        es: "no",
    },
    PhraseEntry {
        pt: "sim",
        en: "yes",
        es: "sí",
    },
    PhraseEntry {
        pt: "agora",
        en: "now",
        es: "ahora",
    },
    PhraseEntry {
        pt: "hoje",
        en: "today",
        es: "hoy",
    },
    PhraseEntry {
        pt: "amanhã",
        en: "tomorrow",
        es: "mañana",
    },
    PhraseEntry {
        pt: "ontem",
        en: "yesterday",
        es: "ayer",
    },
    PhraseEntry {
        pt: "sempre",
        en: "always",
        es: "siempre",
    },
    PhraseEntry {
        pt: "nunca",
        en: "never",
        es: "nunca",
    },
    PhraseEntry {
        pt: "aqui",
        en: "here",
        es: "aquí",
    },
    PhraseEntry {
        pt: "então",
        en: "then",
        es: "entonces",
    },
    PhraseEntry {
        pt: "ainda",
        en: "still",
        es: "todavía",
    },
    PhraseEntry {
        pt: "já",
        en: "already",
        es: "ya",
    },
    // Common workplace and writing verbs
    PhraseEntry {
        pt: "é",
        en: "is",
        es: "es",
    },
    PhraseEntry {
        pt: "são",
        en: "are",
        es: "son",
    },
    PhraseEntry {
        pt: "está",
        en: "is",
        es: "está",
    },
    PhraseEntry {
        pt: "estão",
        en: "are",
        es: "están",
    },
    PhraseEntry {
        pt: "foi",
        en: "was",
        es: "fue",
    },
    PhraseEntry {
        pt: "foram",
        en: "were",
        es: "fueron",
    },
    PhraseEntry {
        pt: "ser",
        en: "be",
        es: "ser",
    },
    PhraseEntry {
        pt: "ter",
        en: "have",
        es: "tener",
    },
    PhraseEntry {
        pt: "tem",
        en: "has",
        es: "tiene",
    },
    PhraseEntry {
        pt: "temos",
        en: "we have",
        es: "tenemos",
    },
    PhraseEntry {
        pt: "fazer",
        en: "make",
        es: "hacer",
    },
    PhraseEntry {
        pt: "faz",
        en: "makes",
        es: "hace",
    },
    PhraseEntry {
        pt: "vamos",
        en: "let's",
        es: "vamos",
    },
    PhraseEntry {
        pt: "podemos",
        en: "we can",
        es: "podemos",
    },
    PhraseEntry {
        pt: "pode",
        en: "can",
        es: "puede",
    },
    PhraseEntry {
        pt: "posso",
        en: "I can",
        es: "puedo",
    },
    PhraseEntry {
        pt: "precisa",
        en: "needs",
        es: "necesita",
    },
    PhraseEntry {
        pt: "precisamos",
        en: "we need",
        es: "necesitamos",
    },
    PhraseEntry {
        pt: "preciso",
        en: "I need",
        es: "necesito",
    },
    PhraseEntry {
        pt: "quero",
        en: "I want",
        es: "quiero",
    },
    PhraseEntry {
        pt: "queremos",
        en: "we want",
        es: "queremos",
    },
    PhraseEntry {
        pt: "revisar",
        en: "review",
        es: "revisar",
    },
    PhraseEntry {
        pt: "revise",
        en: "review",
        es: "revise",
    },
    PhraseEntry {
        pt: "corrigir",
        en: "fix",
        es: "corregir",
    },
    PhraseEntry {
        pt: "melhorar",
        en: "improve",
        es: "mejorar",
    },
    PhraseEntry {
        pt: "atualizar",
        en: "update",
        es: "actualizar",
    },
    PhraseEntry {
        pt: "enviar",
        en: "send",
        es: "enviar",
    },
    PhraseEntry {
        pt: "enviei",
        en: "I sent",
        es: "envié",
    },
    PhraseEntry {
        pt: "escrever",
        en: "write",
        es: "escribir",
    },
    PhraseEntry {
        pt: "ler",
        en: "read",
        es: "leer",
    },
    PhraseEntry {
        pt: "abrir",
        en: "open",
        es: "abrir",
    },
    PhraseEntry {
        pt: "salvar",
        en: "save",
        es: "guardar",
    },
    PhraseEntry {
        pt: "compartilhar",
        en: "share",
        es: "compartir",
    },
    PhraseEntry {
        pt: "agendar",
        en: "schedule",
        es: "programar",
    },
    PhraseEntry {
        pt: "aprovar",
        en: "approve",
        es: "aprobar",
    },
    PhraseEntry {
        pt: "aprovado",
        en: "approved",
        es: "aprobado",
    },
    PhraseEntry {
        pt: "concluir",
        en: "complete",
        es: "completar",
    },
    PhraseEntry {
        pt: "continuar",
        en: "continue",
        es: "continuar",
    },
    PhraseEntry {
        pt: "começar",
        en: "start",
        es: "empezar",
    },
    PhraseEntry {
        pt: "terminar",
        en: "finish",
        es: "terminar",
    },
    PhraseEntry {
        pt: "confirmar",
        en: "confirm",
        es: "confirmar",
    },
    PhraseEntry {
        pt: "verificar",
        en: "verify",
        es: "verificar",
    },
    PhraseEntry {
        pt: "explicar",
        en: "explain",
        es: "explicar",
    },
    PhraseEntry {
        pt: "adicionar",
        en: "add",
        es: "agregar",
    },
    PhraseEntry {
        pt: "remover",
        en: "remove",
        es: "eliminar",
    },
    PhraseEntry {
        pt: "simplificar",
        en: "simplify",
        es: "simplificar",
    },
    PhraseEntry {
        pt: "traduzir",
        en: "translate",
        es: "traducir",
    },
    // Common workplace and writing adjectives & nouns
    PhraseEntry {
        pt: "bom",
        en: "good",
        es: "bueno",
    },
    PhraseEntry {
        pt: "boa",
        en: "good",
        es: "buena",
    },
    PhraseEntry {
        pt: "ótimo",
        en: "great",
        es: "excelente",
    },
    PhraseEntry {
        pt: "ótima",
        en: "great",
        es: "excelente",
    },
    PhraseEntry {
        pt: "novo",
        en: "new",
        es: "nuevo",
    },
    PhraseEntry {
        pt: "nova",
        en: "new",
        es: "nueva",
    },
    PhraseEntry {
        pt: "claro",
        en: "clear",
        es: "claro",
    },
    PhraseEntry {
        pt: "clara",
        en: "clear",
        es: "clara",
    },
    PhraseEntry {
        pt: "conciso",
        en: "concise",
        es: "conciso",
    },
    PhraseEntry {
        pt: "simples",
        en: "simple",
        es: "simple",
    },
    PhraseEntry {
        pt: "importante",
        en: "important",
        es: "importante",
    },
    PhraseEntry {
        pt: "urgente",
        en: "urgent",
        es: "urgente",
    },
    PhraseEntry {
        pt: "pronto",
        en: "ready",
        es: "listo",
    },
    PhraseEntry {
        pt: "pronta",
        en: "ready",
        es: "lista",
    },
    PhraseEntry {
        pt: "correto",
        en: "correct",
        es: "correcto",
    },
    PhraseEntry {
        pt: "correta",
        en: "correct",
        es: "correcta",
    },
    PhraseEntry {
        pt: "longo",
        en: "long",
        es: "largo",
    },
    PhraseEntry {
        pt: "longa",
        en: "long",
        es: "larga",
    },
    PhraseEntry {
        pt: "curto",
        en: "short",
        es: "corto",
    },
    PhraseEntry {
        pt: "curta",
        en: "short",
        es: "corta",
    },
    PhraseEntry {
        pt: "documento",
        en: "document",
        es: "documento",
    },
    PhraseEntry {
        pt: "texto",
        en: "text",
        es: "texto",
    },
    PhraseEntry {
        pt: "relatório",
        en: "report",
        es: "informe",
    },
    PhraseEntry {
        pt: "reunião",
        en: "meeting",
        es: "reunión",
    },
    PhraseEntry {
        pt: "equipe",
        en: "team",
        es: "equipo",
    },
    PhraseEntry {
        pt: "projeto",
        en: "project",
        es: "proyecto",
    },
    PhraseEntry {
        pt: "proposta",
        en: "proposal",
        es: "propuesta",
    },
    PhraseEntry {
        pt: "revisão",
        en: "review",
        es: "revisión",
    },
    PhraseEntry {
        pt: "feedback",
        en: "feedback",
        es: "comentarios",
    },
    PhraseEntry {
        pt: "comentário",
        en: "comment",
        es: "comentario",
    },
    PhraseEntry {
        pt: "comentários",
        en: "comments",
        es: "comentarios",
    },
    PhraseEntry {
        pt: "rascunho",
        en: "draft",
        es: "borrador",
    },
    PhraseEntry {
        pt: "versão",
        en: "version",
        es: "versión",
    },
    PhraseEntry {
        pt: "parágrafo",
        en: "paragraph",
        es: "párrafo",
    },
    PhraseEntry {
        pt: "frase",
        en: "sentence",
        es: "oración",
    },
    PhraseEntry {
        pt: "palavra",
        en: "word",
        es: "palabra",
    },
    PhraseEntry {
        pt: "palavras",
        en: "words",
        es: "palabras",
    },
    PhraseEntry {
        pt: "seção",
        en: "section",
        es: "sección",
    },
    PhraseEntry {
        pt: "título",
        en: "title",
        es: "título",
    },
    PhraseEntry {
        pt: "resumo",
        en: "summary",
        es: "resumen",
    },
    PhraseEntry {
        pt: "conclusão",
        en: "conclusion",
        es: "conclusión",
    },
    PhraseEntry {
        pt: "prazo",
        en: "deadline",
        es: "plazo",
    },
    PhraseEntry {
        pt: "tarefa",
        en: "task",
        es: "tarea",
    },
    PhraseEntry {
        pt: "tarefas",
        en: "tasks",
        es: "tareas",
    },
    PhraseEntry {
        pt: "arquivo",
        en: "file",
        es: "archivo",
    },
    PhraseEntry {
        pt: "mensagem",
        en: "message",
        es: "mensaje",
    },
    PhraseEntry {
        pt: "trabalho",
        en: "work",
        es: "trabajo",
    },
    PhraseEntry {
        pt: "tempo",
        en: "time",
        es: "tiempo",
    },
    PhraseEntry {
        pt: "dia",
        en: "day",
        es: "día",
    },
    PhraseEntry {
        pt: "semana",
        en: "week",
        es: "semana",
    },
    PhraseEntry {
        pt: "mês",
        en: "month",
        es: "mes",
    },
    PhraseEntry {
        pt: "ano",
        en: "year",
        es: "año",
    },
    PhraseEntry {
        pt: "ideia",
        en: "idea",
        es: "idea",
    },
    PhraseEntry {
        pt: "objetivo",
        en: "goal",
        es: "objetivo",
    },
    PhraseEntry {
        pt: "resultado",
        en: "result",
        es: "resultado",
    },
    PhraseEntry {
        pt: "resultados",
        en: "results",
        es: "resultados",
    },
    PhraseEntry {
        pt: "problema",
        en: "problem",
        es: "problema",
    },
    PhraseEntry {
        pt: "solução",
        en: "solution",
        es: "solución",
    },
    PhraseEntry {
        pt: "pergunta",
        en: "question",
        es: "pregunta",
    },
    PhraseEntry {
        pt: "resposta",
        en: "answer",
        es: "respuesta",
    },
    PhraseEntry {
        pt: "atenção",
        en: "attention",
        es: "atención",
    },
    PhraseEntry {
        pt: "ajuda",
        en: "help",
        es: "ayuda",
    },
    PhraseEntry {
        pt: "plano",
        en: "plan",
        es: "plan",
    },
    // Academic, technical & general vocabulary
    PhraseEntry {
        pt: "resultado",
        en: "result",
        es: "resultado",
    },
    PhraseEntry {
        pt: "objetivo",
        en: "goal",
        es: "objetivo",
    },
    PhraseEntry {
        pt: "método",
        en: "method",
        es: "método",
    },
    PhraseEntry {
        pt: "análise",
        en: "analysis",
        es: "análisis",
    },
    PhraseEntry {
        pt: "dados",
        en: "data",
        es: "datos",
    },
    PhraseEntry {
        pt: "sistema",
        en: "system",
        es: "sistema",
    },
    PhraseEntry {
        pt: "modelo",
        en: "model",
        es: "modelo",
    },
    PhraseEntry {
        pt: "processo",
        en: "process",
        es: "proceso",
    },
    PhraseEntry {
        pt: "qualidade",
        en: "quality",
        es: "calidad",
    },
    PhraseEntry {
        pt: "versão",
        en: "version",
        es: "versión",
    },
    PhraseEntry {
        pt: "exemplo",
        en: "example",
        es: "ejemplo",
    },
    PhraseEntry {
        pt: "resumo",
        en: "summary",
        es: "resumen",
    },
    PhraseEntry {
        pt: "conclusão",
        en: "conclusion",
        es: "conclusión",
    },
    PhraseEntry {
        pt: "solução",
        en: "solution",
        es: "solución",
    },
    PhraseEntry {
        pt: "detalhe",
        en: "detail",
        es: "detalle",
    },
    PhraseEntry {
        pt: "equipe",
        en: "team",
        es: "equipo",
    },
    PhraseEntry {
        pt: "usuário",
        en: "user",
        es: "usuario",
    },
    PhraseEntry {
        pt: "idioma",
        en: "language",
        es: "idioma",
    },
    PhraseEntry {
        pt: "correto",
        en: "correct",
        es: "correcto",
    },
    PhraseEntry {
        pt: "simples",
        en: "simple",
        es: "simple",
    },
    PhraseEntry {
        pt: "seguro",
        en: "safe",
        es: "seguro",
    },
    PhraseEntry {
        pt: "importante",
        en: "important",
        es: "importante",
    },
    PhraseEntry {
        pt: "possível",
        en: "possible",
        es: "posible",
    },
    PhraseEntry {
        pt: "necessário",
        en: "necessary",
        es: "necesario",
    },
    // Common workplace verbs & nouns
    PhraseEntry {
        pt: "preciso",
        en: "need",
        es: "necesito",
    },
    PhraseEntry {
        pt: "posso",
        en: "can",
        es: "puedo",
    },
    PhraseEntry {
        pt: "quero",
        en: "want",
        es: "quiero",
    },
    PhraseEntry {
        pt: "tenho",
        en: "have",
        es: "tengo",
    },
    PhraseEntry {
        pt: "concordo",
        en: "agree",
        es: "concuerdo",
    },
    PhraseEntry {
        pt: "discordo",
        en: "disagree",
        es: "discrepo",
    },
    PhraseEntry {
        pt: "enviar",
        en: "send",
        es: "enviar",
    },
    PhraseEntry {
        pt: "receber",
        en: "receive",
        es: "recibir",
    },
    PhraseEntry {
        pt: "revisar",
        en: "review",
        es: "revisar",
    },
    PhraseEntry {
        pt: "atualizar",
        en: "update",
        es: "actualizar",
    },
    PhraseEntry {
        pt: "melhorar",
        en: "improve",
        es: "mejorar",
    },
    PhraseEntry {
        pt: "explicar",
        en: "explain",
        es: "explicar",
    },
    PhraseEntry {
        pt: "confirmar",
        en: "confirm",
        es: "confirmar",
    },
    PhraseEntry {
        pt: "agendar",
        en: "schedule",
        es: "programar",
    },
    PhraseEntry {
        pt: "reunião",
        en: "meeting",
        es: "reunión",
    },
    PhraseEntry {
        pt: "documento",
        en: "document",
        es: "documento",
    },
    PhraseEntry {
        pt: "projeto",
        en: "project",
        es: "proyecto",
    },
    PhraseEntry {
        pt: "prazo",
        en: "deadline",
        es: "plazo",
    },
];

/// Deterministic zero-network phrase and lexicon translator supporting `pt`, `en`, and `es`.
#[derive(Debug, Default)]
pub struct LocalOfflineTranslator;

/// Detailed phrasebook result, including how much of the input was actually translated.
#[derive(Debug, Clone, PartialEq)]
pub struct PhrasebookOutcome {
    pub source_lang: &'static str,
    pub text: String,
    /// Fraction (0.0-1.0) of source words translated.
    pub coverage: f64,
    /// Some words were passed through untranslated.
    pub partial: bool,
    /// Source and target languages are the same; `text` is the input.
    pub unchanged: bool,
}

impl LocalOfflineTranslator {
    #[cfg(test)]
    pub fn translate(
        text: &str,
        source_lang: Option<&str>,
        target_lang: &str,
    ) -> Option<(&'static str, String)> {
        Self::translate_detailed(text, source_lang, target_lang).map(|o| (o.source_lang, o.text))
    }

    pub fn translate_detailed(
        text: &str,
        source_lang: Option<&str>,
        target_lang: &str,
    ) -> Option<PhrasebookOutcome> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let target_base = normalize_primary(target_lang)?;

        let (lead_open, body_after_open) = if let Some(rest) = trimmed.strip_prefix('¿') {
            (Some('¿'), rest)
        } else if let Some(rest) = trimmed.strip_prefix('¡') {
            (Some('¡'), rest)
        } else {
            (None, trimmed)
        };
        let mut end = body_after_open.len();
        while let Some(ch) = body_after_open
            .get(..end)
            .and_then(|s| s.chars().next_back())
        {
            if matches!(ch, '.' | '!' | '?') {
                end = end.saturating_sub(ch.len_utf8());
            } else {
                break;
            }
        }
        let core = body_after_open.get(..end).unwrap_or("").trim();
        let trailing_punct = body_after_open.get(end..).unwrap_or("");
        if core.is_empty() {
            return None;
        }

        let core_lower = core.to_lowercase();
        let forced_src = source_lang.and_then(normalize_primary);

        if let Some(src) = forced_src
            && src == target_base
        {
            return Some(PhrasebookOutcome {
                source_lang: src,
                text: trimmed.to_owned(),
                coverage: 1.0,
                partial: false,
                unchanged: true,
            });
        }

        if let Some((detected_src, entry)) = match forced_src {
            Some(src) => find_exact_phrase(src, &core_lower).map(|e| (src, e)),
            None => detect_entry(&core_lower, target_base),
        } {
            let target_core = entry_for(entry, target_base)?;
            let cased = match_initial_case(core, target_core);
            return Some(PhrasebookOutcome {
                source_lang: detected_src,
                text: wrap_punctuation(&cased, trailing_punct, target_base, lead_open),
                coverage: 1.0,
                partial: false,
                unchanged: false,
            });
        }

        translate_clauses_and_lexicon(core, trailing_punct, lead_open, forced_src, target_base)
    }
}

#[derive(Debug, Clone)]
enum Segment<'a> {
    Word { orig: &'a str, lower: String },
    Sep(&'a str),
}

fn tokenize_segments(text: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut in_word = false;
    let bytes = text.as_bytes();
    for (idx, ch) in text.char_indices() {
        let next_idx = idx.saturating_add(ch.len_utf8());
        let prev_alpha = idx > 0
            && text
                .get(..idx)
                .and_then(|s| s.chars().next_back())
                .is_some_and(char::is_alphabetic);
        let next_alpha = text
            .get(next_idx..)
            .and_then(|s| s.chars().next())
            .is_some_and(char::is_alphabetic);
        let is_internal_joiner = matches!(ch, '\'' | '-') && prev_alpha && next_alpha;
        let is_word_char = ch.is_alphabetic() || is_internal_joiner;

        if idx == 0 {
            in_word = is_word_char;
            continue;
        }
        if is_word_char != in_word {
            if let Some(slice) = text.get(start..idx)
                && !slice.is_empty()
            {
                push_segment(&mut out, slice, in_word);
            }
            start = idx;
            in_word = is_word_char;
        }
    }
    if start < bytes.len()
        && let Some(slice) = text.get(start..)
        && !slice.is_empty()
    {
        push_segment(&mut out, slice, in_word);
    }
    out
}

fn push_segment<'a>(out: &mut Vec<Segment<'a>>, slice: &'a str, is_word: bool) {
    if is_word {
        out.push(Segment::Word {
            orig: slice,
            lower: slice.to_lowercase(),
        });
    } else {
        out.push(Segment::Sep(slice));
    }
}

fn translate_clauses_and_lexicon(
    core: &str,
    trailing_punct: &str,
    lead_open: Option<char>,
    forced_src: Option<&'static str>,
    target_base: &'static str,
) -> Option<PhrasebookOutcome> {
    let segments = tokenize_segments(core);
    let total_words = segments
        .iter()
        .filter(|seg| matches!(seg, Segment::Word { .. }))
        .count();
    if total_words == 0 {
        return None;
    }

    let detected_src = match forced_src {
        Some(src) => src,
        None => detect_segments_source(&segments, core, target_base)?,
    };

    let mut out = String::with_capacity(core.len().saturating_add(16));
    let mut matched_words = 0usize;
    let mut phrase_matches = 0usize;
    let mut sentence_start = true;
    let mut idx = 0usize;

    while let Some(seg) = segments.get(idx) {
        match seg {
            Segment::Sep(sep) => {
                out.push_str(sep);
                if sep.contains(['.', '!', '?', '\n']) {
                    sentence_start = true;
                }
                idx = idx.saturating_add(1);
            }
            Segment::Word { orig, lower } => {
                if let Some((end_idx, words_consumed, entry)) =
                    match_longest_phrase(&segments, idx, detected_src)
                {
                    let target_phrase = entry_for(entry, target_base)?;
                    let cased = match_phrase_case(orig, target_phrase, sentence_start);
                    out.push_str(&cased);
                    matched_words = matched_words.saturating_add(words_consumed);
                    phrase_matches = phrase_matches.saturating_add(1);
                    sentence_start = false;
                    idx = end_idx.saturating_add(1);
                    continue;
                }

                if let Some(entry) = find_lexicon_word(detected_src, lower) {
                    let target_word = entry_for(entry, target_base)?;
                    let cased = match_word_case(orig, target_word, sentence_start, target_base);
                    out.push_str(&cased);
                    matched_words = matched_words.saturating_add(1);
                } else {
                    out.push_str(orig);
                }
                sentence_start = false;
                idx = idx.saturating_add(1);
            }
        }
    }

    if matched_words == 0 {
        return None;
    }
    if phrase_matches == 0 && total_words >= 3 && matched_words.saturating_mul(2) < total_words {
        return None;
    }

    let coverage = (matched_words as f64 / total_words as f64).clamp(0.0, 1.0);
    Some(PhrasebookOutcome {
        source_lang: detected_src,
        text: wrap_punctuation(&out, trailing_punct, target_base, lead_open),
        coverage,
        partial: matched_words < total_words,
        unchanged: false,
    })
}

fn detect_segments_source(
    segments: &[Segment<'_>],
    raw_core: &str,
    target_base: &'static str,
) -> Option<&'static str> {
    let candidates = ["pt", "en", "es"];
    let mut best_lang: Option<&'static str> = None;
    let mut best_score = 0usize;

    for &cand in &candidates {
        if cand == target_base {
            continue;
        }
        let score = score_source_candidate(segments, raw_core, cand, target_base);
        if score > best_score {
            best_score = score;
            best_lang = Some(cand);
        }
    }
    best_lang
}

fn score_source_candidate(
    segments: &[Segment<'_>],
    raw_core: &str,
    cand: &'static str,
    target_base: &'static str,
) -> usize {
    let mut score = 0usize;
    let mut idx = 0usize;
    while let Some(seg) = segments.get(idx) {
        match seg {
            Segment::Sep(_) => idx = idx.saturating_add(1),
            Segment::Word { lower, .. } => {
                if let Some((end_idx, words_consumed, _)) =
                    match_longest_phrase(segments, idx, cand)
                {
                    score = score.saturating_add(words_consumed.saturating_mul(3));
                    idx = end_idx.saturating_add(1);
                    continue;
                }
                if find_lexicon_word(cand, lower).is_some() {
                    let shared_with_other = ["pt", "en", "es"]
                        .iter()
                        .filter(|&&other| other != cand && other != target_base)
                        .any(|&other| find_lexicon_word(other, lower).is_some());
                    score = score.saturating_add(if shared_with_other { 1 } else { 2 });
                }
                idx = idx.saturating_add(1);
            }
        }
    }

    let has_diacritic_hint = (cand == "pt"
        && raw_core
            .chars()
            .any(|c| matches!(c, 'ã' | 'õ' | 'ç' | 'Ã' | 'Õ' | 'Ç')))
        || (cand == "es" && raw_core.chars().any(|c| matches!(c, 'ñ' | 'Ñ' | '¿' | '¡')));
    if has_diacritic_hint {
        score = score.saturating_add(2);
    }
    score
}

fn match_longest_phrase(
    segments: &[Segment<'_>],
    start_idx: usize,
    src_lang: &str,
) -> Option<(usize, usize, &'static PhraseEntry)> {
    let mut best: Option<(usize, usize, &'static PhraseEntry)> = None;
    let mut best_len = 0usize;

    for entry in PHRASEBOOK {
        let Some(src_phrase) = entry_for(entry, src_lang) else {
            continue;
        };
        if !src_phrase.contains(' ') {
            continue;
        }
        if src_phrase.len() <= best_len {
            continue;
        }
        if let Some((end_idx, words_consumed)) =
            segments_match_phrase(segments, start_idx, src_phrase)
        {
            best_len = src_phrase.len();
            best = Some((end_idx, words_consumed, entry));
        }
    }
    best
}

fn segments_match_phrase(
    segments: &[Segment<'_>],
    start_idx: usize,
    src_phrase: &str,
) -> Option<(usize, usize)> {
    let mut buf = String::with_capacity(src_phrase.len());
    let mut words_consumed = 0usize;
    let mut idx = start_idx;

    while let Some(seg) = segments.get(idx) {
        match seg {
            Segment::Word { lower, .. } => {
                buf.push_str(lower);
                words_consumed = words_consumed.saturating_add(1);
                if buf.len() == src_phrase.len() {
                    return (buf == src_phrase).then_some((idx, words_consumed));
                }
                if buf.len() > src_phrase.len() || !src_phrase.starts_with(&buf) {
                    return None;
                }
            }
            Segment::Sep(sep) => {
                if sep.contains(['.', '!', '?', '\n']) {
                    return None;
                }
                buf.push_str(&sep.to_lowercase());
                if buf.len() > src_phrase.len() || !src_phrase.starts_with(&buf) {
                    return None;
                }
            }
        }
        idx = idx.saturating_add(1);
    }
    None
}

fn find_exact_phrase(src_lang: &str, core_lower: &str) -> Option<&'static PhraseEntry> {
    PHRASEBOOK
        .iter()
        .find(|entry| entry_for(entry, src_lang) == Some(core_lower))
}

fn find_lexicon_word(src_lang: &str, word_lower: &str) -> Option<&'static PhraseEntry> {
    WORD_LEXICON
        .iter()
        .find(|entry| entry_for(entry, src_lang) == Some(word_lower))
}

fn entry_for(entry: &'static PhraseEntry, lang: &str) -> Option<&'static str> {
    match lang {
        "pt" => Some(entry.pt),
        "en" => Some(entry.en),
        "es" => Some(entry.es),
        _ => None,
    }
}

fn wrap_punctuation(
    core: &str,
    trailing_punct: &str,
    target_base: &str,
    lead_open: Option<char>,
) -> String {
    let mut formatted = String::with_capacity(core.len() + trailing_punct.len() + 2);
    if target_base == "es" {
        if trailing_punct.contains('?') {
            formatted.push('¿');
        } else if trailing_punct.contains('!') {
            formatted.push('¡');
        }
    } else {
        let _ = lead_open;
    }
    formatted.push_str(core);
    formatted.push_str(trailing_punct);
    formatted
}

fn detect_entry(
    core_lower: &str,
    target_base: &str,
) -> Option<(&'static str, &'static PhraseEntry)> {
    if target_base != "pt"
        && let Some(entry) = PHRASEBOOK.iter().find(|entry| entry.pt == core_lower)
    {
        return Some(("pt", entry));
    }
    if target_base != "en"
        && let Some(entry) = PHRASEBOOK.iter().find(|entry| entry.en == core_lower)
    {
        return Some(("en", entry));
    }
    if target_base != "es"
        && let Some(entry) = PHRASEBOOK.iter().find(|entry| entry.es == core_lower)
    {
        return Some(("es", entry));
    }
    None
}

fn normalize_primary(tag: &str) -> Option<&'static str> {
    let primary = tag
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match primary.as_str() {
        "pt" => Some("pt"),
        "en" => Some("en"),
        "es" => Some("es"),
        _ => None,
    }
}

fn match_initial_case(original: &str, replacement: &str) -> String {
    if original.chars().next().is_some_and(char::is_uppercase) {
        let mut chars = replacement.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => String::new(),
        }
    } else {
        replacement.to_owned()
    }
}

fn match_phrase_case(first_word: &str, replacement: &str, sentence_start: bool) -> String {
    if sentence_start || first_word.chars().next().is_some_and(char::is_uppercase) {
        match_initial_case(first_word, replacement)
    } else {
        replacement.to_owned()
    }
}

fn match_word_case(
    original: &str,
    replacement: &str,
    sentence_start: bool,
    target_base: &str,
) -> String {
    let alpha_count = original.chars().filter(|c| c.is_alphabetic()).count();
    if alpha_count > 1
        && original
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase)
    {
        return replacement.to_uppercase();
    }
    if original == "I" && !sentence_start && target_base != "en" {
        return replacement.to_owned();
    }
    if sentence_start || original.chars().next().is_some_and(char::is_uppercase) {
        let mut chars = replacement.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => String::new(),
        }
    } else {
        replacement.to_owned()
    }
}

/// Returns the byte span of the last non-empty sentence or line segment in `doc_text`.
pub(crate) fn last_segment_span(doc_text: &str) -> Option<(usize, usize)> {
    let trimmed = doc_text.trim_end();
    let end = trimmed.len();
    if end == 0 {
        return None;
    }

    let body_prefix = match trimmed.chars().next_back() {
        Some(ch @ ('.' | '!' | '?')) => end.saturating_sub(ch.len_utf8()),
        _ => end,
    };

    let raw_start = doc_text
        .get(..body_prefix)
        .and_then(|slice| {
            slice
                .char_indices()
                .rev()
                .find(|&(_, ch)| matches!(ch, '\n' | '.' | '!' | '?'))
                .map(|(idx, ch)| idx + ch.len_utf8())
        })
        .unwrap_or(0);

    let leading_ws = doc_text
        .get(raw_start..end)
        .map(|slice| slice.len() - slice.trim_start().len())
        .unwrap_or(0);
    let start = raw_start + leading_ws;
    (start < end).then_some((start, end))
}

pub(crate) fn translate_live(
    session: &mut Session,
    explicit_text: Option<&str>,
    apply: bool,
) -> Result<TranslationResult, CmdError> {
    translate_live_with(session, explicit_text, apply, false)
}

pub(crate) fn translate_live_with(
    session: &mut Session,
    explicit_text: Option<&str>,
    apply: bool,
    allow_when_disabled: bool,
) -> Result<TranslationResult, CmdError> {
    let config = session.doc.live_translation.clone();
    if !config.enabled && !allow_when_disabled && explicit_text.is_none() {
        return Err(CmdError::Disabled(
            "live translation is disabled; enable it via `translate.configure`".to_owned(),
        ));
    }

    let (source_text, target_span) = if let Some(text) = explicit_text {
        if text.trim().is_empty() {
            return Err(CmdError::Params("`text` must not be empty".to_owned()));
        }
        let doc_text = session.doc.text();
        let matched_span = last_segment_span(doc_text)
            .filter(|&(start, end)| doc_text.get(start..end) == Some(text.trim()))
            .and_then(|(start, end)| session.doc.span(start, end).ok());
        (text.trim().to_owned(), matched_span)
    } else {
        let doc_text = session.doc.text();
        let Some((start, end)) = last_segment_span(doc_text) else {
            return Err(CmdError::Disabled("the document is empty".to_owned()));
        };
        let span = session.doc.span(start, end)?;
        let slice = session.doc.slice(span)?.to_owned();
        (slice, Some(span))
    };

    let (detected_src, translated_text, backend, coverage, partial, unchanged) =
        match LocalOfflineTranslator::translate_detailed(
            &source_text,
            config.source_lang.as_deref(),
            &config.target_lang,
        ) {
            Some(o) if o.unchanged => (
                o.source_lang.to_owned(),
                o.text,
                "identity".to_owned(),
                1.0,
                false,
                true,
            ),
            Some(o) => (
                o.source_lang.to_owned(),
                o.text,
                "phrasebook".to_owned(),
                o.coverage,
                o.partial,
                false,
            ),
            None => {
                // Never guess the source from the document language: detect it from the text.
                let src = match config.source_lang.clone() {
                    Some(src) => src,
                    None => grammarcraft_rules::detect_language(&source_text).to_owned(),
                };
                let (out, label) = session.ai.translate_with_cloud(
                    Some(src.as_str()),
                    &config.target_lang,
                    &source_text,
                )?;
                (src, out, label, 1.0, false, false)
            }
        };

    let mut applied = false;
    let mut result_span = target_span;
    if apply {
        if let Some(span) = target_span {
            let mut candidate = Document::clone(&session.doc);
            candidate.replace_span(span, &translated_text)?;
            session.commit_span_replace(candidate, span.start(), span.end(), &translated_text)?;
            let new_end = span.start().saturating_add(translated_text.len());
            result_span = session.doc.span(span.start(), new_end).ok();
            applied = true;
        } else if session.doc.is_empty() {
            let mut candidate = Document::clone(&session.doc);
            candidate.set_text(&translated_text)?;
            session.commit_full_text(candidate)?;
            result_span = session.doc.span(0, translated_text.len()).ok();
            applied = true;
        } else {
            let suffix_sep = if session.doc.text().ends_with([' ', '\n']) {
                ""
            } else {
                " "
            };
            let insertion = format!("{suffix_sep}{translated_text}");
            let end = session.doc.len_bytes();
            let tail = TextSpan::new(session.doc.text(), end, end)?;
            let mut candidate = Document::clone(&session.doc);
            candidate.replace_span(tail, &insertion)?;
            session.commit_span_replace(candidate, end, end, &insertion)?;
            let start = end.saturating_add(suffix_sep.len());
            result_span = session
                .doc
                .span(start, start.saturating_add(translated_text.len()))
                .ok();
            applied = true;
        }
    }

    Ok(TranslationResult {
        span: result_span,
        source_text,
        translated_text,
        source_lang: detected_src,
        target_lang: config.target_lang,
        backend,
        applied,
        coverage,
        partial,
        unchanged,
    })
}
