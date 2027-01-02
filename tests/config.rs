use digivigcam::config::{Camera, Config, Familia, Fluxo};

fn cam(familia: Familia, ip: &str) -> Camera {
    Camera { id: 1, nome: "Portão".into(), ip: ip.parse().unwrap(), porta: 554, usuario: "ver".into(), familia, ptz: None, som: false }
}

#[test]
fn enderecos_confirmados_nas_cameras() {
    let u = cam(Familia::Uniview, "192.168.1.50");
    assert_eq!(u.endereco(Fluxo::Principal, "x").unwrap().as_str(), "rtsp://192.168.1.50:554/media/video1");
    assert_eq!(u.endereco(Fluxo::Secundario, "x").unwrap().as_str(), "rtsp://192.168.1.50:554/media/video2");
    let y = cam(Familia::Ygtek, "192.168.1.52");
    assert_eq!(y.endereco(Fluxo::Principal, "a").unwrap().as_str(), "rtsp://192.168.1.52:554/profile0");
    assert_eq!(y.endereco(Fluxo::Secundario, "a").unwrap().as_str(), "rtsp://192.168.1.52:554/profile1");
    let x = cam(Familia::Xiongmai, "192.168.1.51");
    assert_eq!(
        x.endereco(Fluxo::Secundario, "a@&#1").unwrap().as_str(),
        "rtsp://192.168.1.51:554/user=ver&password=a%40%26%231&channel=1&stream=1.sdp?"
    );
}

#[test]
fn so_aceita_rede_local_e_ids_unicos() {
    assert!(cam(Familia::Uniview, "192.168.1.50").validar().is_ok());
    assert!(cam(Familia::Uniview, "8.8.8.8").validar().is_err());
    let c = cam(Familia::Uniview, "192.168.1.50");
    assert!(Config { cameras: vec![c.clone(), c], ..Default::default() }.validar().is_err());
}

#[test]
fn cadastro_antigo_sem_ptz_continua_abrindo() {
    let ler = |familia: &str, extra: &str| -> Camera {
        serde_json::from_str(&format!(r#"{{"id":1,"nome":"x","ip":"192.168.1.50","porta":554,"usuario":"ver","familia":"{familia}"{extra}}}"#)).unwrap()
    };
    assert!(ler("uniview", "").tem_ptz() && ler("xiongmai", "").tem_ptz() && !ler("ygtek", "").tem_ptz());
    assert!(!ler("uniview", r#","ptz":false"#).tem_ptz() && ler("ygtek", r#","ptz":true"#).tem_ptz());
    // O som só é gravado a pedido, e marcá-lo não refaz a conexão do vídeo.
    let com_som = ler("uniview", r#","som":true"#);
    assert!(!ler("uniview", "").som && com_som.som && com_som.mesma_conexao(&ler("uniview", "")));
}
