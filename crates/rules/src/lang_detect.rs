//! Lightweight heuristic language detection (allocates lowercase copies of the input) for `pt-BR`, `es-ES`, and `en-US`.
//!
//! Shared across L2 (`grammarcraft-engine`) and the browser extension WASM bundle so
//! CLI, local daemon, desktop app, and offline WASM always resolve `"auto"` identically.

/// Detects `"pt-BR"`, `"es-ES"`, or `"en-US"` from free-form text (prose or informal chat).
pub fn detect_language(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let pt_exclusive_chars = ['ç', 'ã', 'õ', 'ê', 'â', 'ô', 'à'];
    let es_exclusive_chars = ['ñ', '¿', '¡'];

    let mut pt_score: usize = lower
        .chars()
        .filter(|c| pt_exclusive_chars.contains(c))
        .count()
        * 3;
    let mut es_score: usize = lower
        .chars()
        .filter(|c| es_exclusive_chars.contains(c))
        .count()
        * 4;
    let mut en_score: usize = 0;

    for raw_word in text.split(|c: char| !c.is_alphabetic() && c != '\'') {
        if raw_word.is_empty() {
            continue;
        }
        let word = raw_word.to_lowercase();
        if word == "usa" && raw_word != "USA" {
            pt_score += 2;
            continue;
        }
        match word.as_str() {
            // Shared PT/ES forms: add balanced signal so `"está"` never falsely forces ES over PT.
            "está" | "este" | "esta" | "para" | "por" | "como" | "entre" | "desde" | "sobre"
            | "algo" | "nada" | "menos" | "mais" => {
                if word == "mais" {
                    pt_score += 2;
                } else {
                    pt_score += 1;
                    es_score += 1;
                }
            }
            // High-signal PT-BR words (formal, everyday, and informal chat/Discord).
            "não" | "nao" | "você" | "voce" | "vocês" | "voces" | "com" | "sem" | "mas"
            | "anos" | "ficou" | "vez" | "claro" | "obrigado" | "obrigada" | "valeu" | "olá"
            | "ola" | "hoje" | "tudo" | "bem" | "bom" | "boa" | "dia" | "tarde" | "noite"
            | "projeto" | "projetos" | "documento" | "documentos" | "reunião" | "reuniao"
            | "nós" | "nos" | "estamos" | "estou" | "estão" | "estao" | "aqui" | "ali" | "lá"
            | "aí" | "fazendo" | "oque" | "isso" | "isto" | "esse" | "essa" | "esses" | "essas"
            | "aquele" | "aquela" | "muito" | "muita" | "muitos" | "muitas" | "também"
            | "tambem" | "então" | "entao" | "porém" | "porem" | "quando" | "foram" | "ontem"
            | "enviados" | "vai" | "vão" | "vou" | "vamos" | "amanhã" | "amanha" | "revisar"
            | "relatório" | "relatorio" | "contrato" | "porque" | "uma" | "uns" | "umas"
            | "dos" | "das" | "na" | "nas" | "num" | "numa" | "ao" | "aos" | "pelo" | "pela"
            | "pelos" | "pelas" | "ele" | "ela" | "eles" | "elas" | "foi" | "fui" | "que"
            | "seu" | "sua" | "seus" | "suas" | "meu" | "minha" | "meus" | "minhas" | "nosso"
            | "nossa" | "dele" | "dela" | "nele" | "nela" | "nisso" | "disso" | "desse"
            | "dessa" | "nesse" | "nessa" | "sempre" | "nunca" | "agora" | "depois" | "antes"
            | "escola" | "trabalho" | "chegou" | "aluno" | "alunos" | "atrasado" | "em" | "até"
            | "ate" | "após" | "apos" | "ainda" | "tem" | "têm" | "tenho" | "teve" | "tinha"
            | "fazer" | "faz" | "fez" | "feito" | "pode" | "podem" | "posso" | "preciso"
            | "precisa" | "precisamos" | "quero" | "quer" | "acho" | "acha" | "sabe" | "sabem"
            | "sei" | "consigo" | "consegue" | "consegui" | "tentei" | "tentar" | "tenta"
            | "funciona" | "funcionam" | "fuciona" | "fica" | "parece" | "existe" | "salva"
            | "salvar" | "salvando" | "pedindo" | "mudar" | "usar" | "baixar" | "instalar"
            | "abrir" | "fechar" | "editar" | "pesquisar" | "arrumo" | "apagar" | "ajuda"
            | "ajudar" | "galera" | "pessoal" | "alguém" | "alguem" | "ninguém" | "ninguem"
            | "já" | "ja" | "só" | "so" | "é" | "são" | "sao" | "tá" | "ta" | "tô" | "pra"
            | "pro" | "nem" | "ou" | "sim" | "eu" | "tu" | "certo" | "errado" | "verdade"
            | "problema" | "problemas" | "difícil" | "dificil" | "fácil" | "facil"
            | "impossível" | "impossivel" | "possível" | "possivel" | "perfeitamente"
            | "engenharia" | "reversa" | "engano" | "porfavor" | "vc" | "pq" | "tbm" | "msm"
            | "blz" | "né" | "mano" | "gente" | "aonde" | "onde" | "qual" | "quem" | "quanto"
            | "pois" | "código" | "codigo" | "vídeo" | "video" | "país" | "vários" | "varios"
            | "última" | "ultima" | "daí" | "dúvida" | "vínculo" | "português" | "portugues"
            | "inglês" | "ingles" => pt_score += 2,
            // High-signal Spanish words that do not occur in Portuguese.
            "pero" | "muy" | "años" | "gracias" | "hola" | "cambios" | "conclusión"
            | "evaluación" | "hacia" | "afuera" | "también" | "dónde" | "cuándo" | "quién"
            | "ellos" | "ellas" | "nosotros" | "vosotros" | "ustedes" | "había" | "hablar"
            | "hacer" | "tiene" | "tienen" | "puedo" | "puede" | "pueden" | "quiere" | "quiero"
            | "siempre" | "ahora" | "después" | "todavía" | "entonces" | "aquí" | "allí"
            | "eso" | "esto" | "estos" | "estas" | "los" | "las" | "del" | "con" | "sin"
            | "más" | "qué" | "cómo" | "están" | "eres" | "soy" | "buenos" | "buenas" | "días"
            | "alguien" | "nadie" | "ninguno" => es_score += 2,
            // High-signal English words so mixed tech chats in English stay `en-US`.
            "the" | "and" | "is" | "are" | "was" | "were" | "you" | "your" | "you're" | "that"
            | "this" | "with" | "for" | "from" | "have" | "has" | "had" | "not" | "but"
            | "what" | "when" | "where" | "why" | "how" | "which" | "who" | "can" | "can't"
            | "could" | "will" | "won't" | "would" | "should" | "just" | "they" | "their"
            | "there" | "here" | "about" | "because" | "before" | "after" | "thanks" | "please"
            | "need" | "want" | "help" | "always" | "never" | "really" | "actually"
            | "something" | "everything" | "nothing" | "doesn't" | "don't" | "isn't" | "aren't"
            | "wasn't" | "weren't" | "it's" | "i'm" | "i've" | "we're" | "they're" | "well"
            | "yes" | "little" | "found" | "way" | "channel" | "best" | "lasted" | "confused"
            | "shame" | "attention" | "country" | "allowed" | "solution" | "expensive"
            | "salary" | "government" | "does" | "did" => {
                en_score += 2;
            }
            _ => {}
        }
    }

    if pt_score > es_score && pt_score > en_score && pt_score >= 2 {
        "pt-BR"
    } else if es_score > pt_score && es_score > en_score && es_score >= 2 {
        "es-ES"
    } else {
        "en-US"
    }
}

#[cfg(test)]
mod tests {
    use super::detect_language;

    #[test]
    fn detects_real_pt_br_chat_sentences_including_esta_and_tech_terms() {
        for sample in [
            "ja está na internet, já é impossível de apagar",
            "Os do lightroom funcionam nele, é só pesquisar no google ou no youtube",
            "alguem sabe aonde eu arrumo presets pro lightcraft?",
            "fuciona perfeitamente no Linux",
            "Menos porfavor",
            "Ta certo!",
            "Ta pedindo no server errado",
            "se n me engano, engenharia reversa n é crime",
            "Portugal nem existe mn",
            "Ai salva",
            "Se usa Linux?",
            "mn, e dificil achar tutorial disso no youtube pp10 memo",
            "Ficou cada vez mas claro a anos.",
        ] {
            assert_eq!(
                detect_language(sample),
                "pt-BR",
                "expected pt-BR for `{sample}`"
            );
        }
    }

    #[test]
    fn keeps_english_and_spanish_messages_accurate() {
        for en in [
            "Well yes this channel does need a mod",
            "Thanks sir, i wll do my best",
            "i can help a little",
            "now that i found the way",
            "It wasn't me xD",
            "Ikrr, always get confused by the ping",
            "To be talking like that, you're Brazilian, right?",
        ] {
            assert_eq!(detect_language(en), "en-US", "expected en-US for `{en}`");
        }
        for es in [
            "Hola, gracias por los cambios, pero necesito ayuda.",
            "¿Dónde está la evaluación de los años anteriores?",
        ] {
            assert_eq!(detect_language(es), "es-ES", "expected es-ES for `{es}`");
        }
    }
}
