//! Exportar em um computador e importar em outro, com cofres e cadastros separados.
use base64::{engine::general_purpose::STANDARD, Engine};
use digivigcam::config::Config;
use digivigcam::ponte::{Central, Cofre};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const FRASE: &str = "frase longa de teste";

#[derive(Clone, Default)]
struct Falso(Arc<Mutex<HashMap<u32, String>>>);
impl Cofre for Falso {
    fn ler(&self, id: u32) -> Option<String> {
        self.0.lock().unwrap().get(&id).cloned()
    }
    fn gravar(&self, id: u32, s: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(id, s.into());
        Ok(())
    }
    fn apagar(&self, id: u32) {
        self.0.lock().unwrap().remove(&id);
    }
}

struct Pc {
    central: Arc<Central>,
    cofre: Falso,
    salvo: Arc<Mutex<Config>>,
}

fn pc() -> Pc {
    let (cofre, salvo) = (Falso::default(), Arc::new(Mutex::new(Config::default())));
    let s = salvo.clone();
    let gravar = move |c: &Config| {
        *s.lock().unwrap() = c.clone();
        Ok(())
    };
    let central = Central::nova(Config::default(), Box::new(cofre.clone()), Box::new(gravar), std::env::temp_dir(), tokio::runtime::Handle::current());
    Pc { central, cofre, salvo }
}

impl Pc {
    async fn post(&self, caminho: &str, v: Value) -> (u16, Vec<u8>) {
        let r = self.central.atender("POST", caminho, v.to_string().as_bytes()).await;
        (r.codigo, r.corpo)
    }
    async fn importar(&self, arquivo: &[u8], senha: &str) -> (u16, Value) {
        let (c, b) = self.post("/api/importar", json!({ "senha": senha, "arquivo": STANDARD.encode(arquivo) })).await;
        (c, serde_json::from_slice(&b).unwrap())
    }
    fn senha(&self, id: u32) -> Option<String> {
        self.cofre.ler(id)
    }
}

fn cam(id: u32, nome: &str, senha: &str) -> Value {
    json!({ "id": id, "nome": nome, "ip": "127.0.0.1", "porta": 1, "usuario": "ver", "familia": "ygtek", "senha": senha })
}

#[tokio::test]
async fn leva_tudo_para_outro_computador() {
    let a = pc();
    assert_eq!(a.post("/api/exportar", json!({ "senha": FRASE })).await.0, 400, "sem câmeras");
    let mut fixa = cam(1, "Portão", "Ç@& #1");
    fixa["ptz"] = json!(false);
    fixa["som"] = json!(true);
    assert_eq!(a.post("/api/cameras", json!([fixa, cam(2, "Quintal", "")])).await.0, 200);
    assert_eq!(a.salvo.lock().unwrap().cameras[0].ptz, Some(false));
    let pasta = std::env::temp_dir().join("digivigcam-copia");
    assert_eq!(a.post("/api/gravacao/ajustes", json!({ "pasta": pasta, "limiteGb": 7, "continuas": [2] })).await.0, 200);
    assert_eq!(a.post("/api/exportar", json!({ "senha": "curta" })).await.0, 400);
    let (codigo, arquivo) = a.post("/api/exportar", json!({ "senha": FRASE })).await;
    assert_eq!(codigo, 200);
    for t in ["Portão", "127.0.0.1", "Ç@& #1", "ygtek"] {
        assert!(!arquivo.windows(t.len()).any(|j| j == t.as_bytes()), "{t} legível no arquivo");
    }

    // O destino já tem câmeras com os mesmos identificadores e mais uma.
    let b = pc();
    b.post("/api/cameras", json!([cam(1, "Velha", "a1"), cam(2, "Velha 2", "a2"), cam(3, "Velha 3", "a3")])).await;
    let antes = b.salvo.lock().unwrap().clone();
    let mut adulterado = arquivo.clone();
    *adulterado.last_mut().unwrap() ^= 1;
    for (arq, senha) in [(&arquivo[..], "frase longa errada"), (&adulterado, FRASE), (&arquivo[..60], FRASE), (b"{}", FRASE)] {
        assert_eq!(b.importar(arq, senha).await.0, 400);
    }
    assert_eq!(*b.salvo.lock().unwrap(), antes);
    assert_eq!(b.senha(1).as_deref(), Some("a1"));

    let (codigo, r) = b.importar(&arquivo, FRASE).await;
    assert_eq!((codigo, &r["cameras"], &r["semSenha"], &r["pastaTrocada"]), (200, &json!(2), &json!(["Quintal"]), &json!(false)));
    assert_eq!(*b.salvo.lock().unwrap(), *a.salvo.lock().unwrap());
    assert_eq!(b.senha(1).as_deref(), Some("Ç@& #1"));
    // A senha da câmera antiga de mesmo número não é enviada à nova.
    assert_eq!((b.senha(2), b.senha(3)), (None, None));
}

#[tokio::test]
async fn pasta_que_nao_existe_no_destino_volta_ao_padrao() {
    // Um arquivo no lugar de uma pasta impede criá-la, como uma unidade que não existe.
    let trava = std::env::temp_dir().join(format!("digivigcam-trava-{}", std::process::id()));
    let a = pc();
    a.post("/api/cameras", json!([cam(1, "Portão", "x")])).await;
    assert_eq!(a.post("/api/gravacao/ajustes", json!({ "pasta": trava.join("v"), "limiteGb": 7, "continuas": [] })).await.0, 200);
    let arquivo = a.post("/api/exportar", json!({ "senha": FRASE })).await.1;
    std::fs::remove_dir_all(&trava).unwrap();
    std::fs::write(&trava, "").unwrap();
    let b = pc();
    let (codigo, r) = b.importar(&arquivo, FRASE).await;
    std::fs::remove_file(&trava).unwrap();
    assert_eq!((codigo, &r["pastaTrocada"]), (200, &json!(true)));
    let g = b.salvo.lock().unwrap().gravacao.clone();
    assert_eq!((g.pasta, g.limite_gb), (None, 7));
}

#[tokio::test]
async fn grava_onde_a_pessoa_escolher() {
    let pasta = std::env::temp_dir().join(format!("digivigcam-escolha-{}", std::process::id()));
    std::fs::create_dir_all(&pasta).unwrap();
    let a = pc();
    a.post("/api/cameras", json!([cam(1, "Portão", "x")])).await;
    let p = pasta.clone();
    a.central.definir_escolha(Box::new(move |nome| match nome {
        "cancelar" => Ok(None),
        "sem-janela" => Err("falhou".into()),
        n => Ok(Some(p.join(n))),
    }));
    let exportar = |nome: &'static str| a.post("/api/exportar", json!({ "senha": FRASE, "nome": nome }));
    let (codigo, r) = exportar("minha.digivigcam").await;
    let destino = pasta.join("minha.digivigcam");
    assert_eq!((codigo, serde_json::from_slice::<Value>(&r).unwrap()), (200, json!({ "salvo": destino })));
    assert_eq!(pc().importar(&std::fs::read(&destino).unwrap(), FRASE).await.0, 200);
    assert_eq!(exportar("cancelar").await, (200, br#"{"salvo":null}"#.to_vec()));
    assert_eq!(exportar("nao/existe").await.0, 400);
    // Sem janela, a tela recebe o arquivo e o baixa.
    assert_eq!(pc().importar(&exportar("sem-janela").await.1, FRASE).await.0, 200);
    assert_eq!(std::fs::read_dir(&pasta).unwrap().count(), 1);
    std::fs::remove_dir_all(&pasta).unwrap();
}
