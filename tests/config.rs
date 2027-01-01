use digivigcam::config::{Camera, Config, Familia, Fluxo};

fn cam(familia: Familia, ip: &str) -> Camera {
    Camera { id: 1, nome: "Portão".into(), ip: ip.parse().unwrap(), porta: 554, usuario: "ver".into(), familia, principal: String::new(), secundario: String::new() }
}

#[test]
fn enderecos_confirmados_nas_cameras() {
    let u = cam(Familia::Uniview, "192.168.1.50");
    assert_eq!(u.endereco(Fluxo::Principal, "x").unwrap().as_str(), "rtsp://192.168.1.50:554/media/video1");
    assert_eq!(u.endereco(Fluxo::Secundario, "x").unwrap().as_str(), "rtsp://192.168.1.50:554/media/video2");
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

fn outra(principal: &str, secundario: &str, senha: &str) -> Result<Camera, String> {
    let mut c = cam(Familia::Outra, "192.168.1.52");
    (c.principal, c.secundario) = (principal.into(), secundario.into());
    c.arrumar(senha).map(|()| c)
}

#[test]
fn endereco_digitado_de_outra_marca() {
    let c = outra("rtsp://adm:a@b/c#1@192.168.1.52:8554/live/ch0?x=1", "/live/ch1", "a@b/c#1").unwrap();
    assert_eq!((c.porta, c.principal.as_str()), (8554, "/live/ch0?x=1"));
    assert_eq!(c.endereco(Fluxo::Principal, "s").unwrap().as_str(), "rtsp://192.168.1.52:8554/live/ch0?x=1");
    assert_eq!(c.endereco(Fluxo::Secundario, "s").unwrap().path(), "/live/ch1");
    // Sem o secundário, vale o principal; sem nenhum, pergunta à câmera.
    assert_eq!(outra("live", "", "s").unwrap().endereco(Fluxo::Secundario, "s").unwrap().path(), "/live");
    assert!(outra("", "", "s").unwrap().sem_endereco());
    for ruim in ["rtsp://192.168.1.99/live", "http://192.168.1.52/live", "rtsp://192.168.1.52:x/live", "/a b"] {
        assert!(outra(ruim, "", "s").is_err(), "{ruim}");
    }
    assert!(outra("", "/live", "s").is_err());
}

#[test]
fn senha_no_endereco_nao_vai_para_o_arquivo() {
    let c = outra("rtsp://adm:Ab@1@192.168.1.52/cam?channel=1&subtype=0", "", "Ab@1").unwrap();
    assert_eq!(c.principal, "/cam?channel=1&subtype=0");
    // Com ou sem a senha no campo próprio, e com qualquer nome de parâmetro.
    for senha in ["Ab@1", "1234", ""] {
        for ruim in ["/v?user=adm&password=Ab@1", "/v?x=Ab%401&ch=1", "/v?k=1234", "/user=adm_k=1234_channel=1", "/v?a=1&b=x=y"] {
            assert!(outra(ruim, "", senha).is_err(), "{ruim} {senha}");
        }
    }
    assert!(outra("/live/adm/Ab%401", "", "Ab@1").is_err());
    assert!(outra("/live/adm/1234", "", "1234").is_err());
}
