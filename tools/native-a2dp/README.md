# LDAC com o Bluetooth nativo do Windows

Este protótipo para Windows 11 x64 usa um driver de perfil KMDF/ACX para o Sony WH-1000XM5 e um codificador em primeiro plano. O Windows mantém o controle do rádio e do pareamento. A interface gráfica original continua usando WinUSB. Para testar esta variante, entre pela linha de comando.

**Estado de laboratório.** O build gera arquivos sem assinatura e não inclui instalador. Ainda falta validar o áudio em hardware e a convivência com outros periféricos. Mantenha o Secure Boot ativo. Um pacote aprovado para o ambiente de teste precisa seguir os [requisitos de assinatura da Microsoft](https://learn.microsoft.com/windows-hardware/drivers/dashboard/driver-signing-offerings).

## O que muda

- O INF seleciona apenas `BTHENUM` com `VID&0002054c_PID&0df0`. O perfil `110B` cobre áudio estéreo, `110E` controla AVRCP e `110C` fica ocioso para evitar disputa pelo canal de controle. O próprio driver confere esses IDs e rejeita associações desconhecidas. O INF vale para todas as unidades desse modelo. Ele não inclui o rádio USB nem o perfil de chamadas HFP.
- O novo serviço de kernel usa o nome `BlueCasterXm5` e um GUID de interface exclusivo do fork. A aplicação em modo usuário roda em primeiro plano, sem serviço de sistema. O processo recebe o endereço do fone e as preferências por um canal de entrada privado. O perfil padrão usa estéreo a 48 kHz, qualidade SQ e taxa adaptativa. HQ aumenta o alvo inicial. O link pode negociar SBC.
- Os comandos nativos entram no núcleo antes da inicialização de WinUSB. Eles não atribuem drivers, importam chaves de pareamento, alteram a saída padrão, registram serviços ou instalam certificados.
- A detecção na CLI usa pareamento clássico autenticado, nome do modelo e classe de áudio. Nomes personalizados podem impedir a detecção. A CLI recusa escolher entre dois XM5 distintos. O endereço seleciona a sessão, enquanto o INF seleciona o modelo.

## Compilar e testar sem hardware

Use um terminal de desenvolvimento MSVC x64 com o Windows SDK 10.0.26100, CMake, Ninja, Python 3.11+ e o Rust indicado em `rust-toolchain.toml`. Execute os comandos na raiz do fork. Para compilar o núcleo completo, inicialize os submódulos conforme [CONTRIBUTING.md](../../CONTRIBUTING.md). O cliente independente pode ser compilado separadamente.

```powershell
cargo test --locked -p bluecaster-native
cargo build --locked -p bluecaster-native
python tools/native-a2dp/test_native.py
python tools/native-a2dp/build.py
```

O último comando baixa o código-fonte fixado e verifica o SHA-256 antes de extrair e compilar. Use `--archive <arquivo.zip>` para fornecer uma cópia local do mesmo ZIP. Para gerar também `BlueCasterXm5.sys` e `BlueCasterXm5.inf`, acrescente `--wdk <raiz-do-WDK>`. A raiz deve conter `Include`, `Lib` e `bin` do WDK 10.0.26100.0, incluindo KMDF 1.31 e ACX 1.1. O teste de compilação usou a pasta `c` do pacote Microsoft.Windows.WDK.x64 10.0.26100.6584. Os artefatos ficam em `build/native-a2dp/`, fora do Git.

O teste C cobre os três perfis e rejeita rádio, HFP, outro modelo, IDs incompletos e perfis contraditórios. O build também executa os testes de protocolo e codificação do projeto de origem e gera um tom estéreo local para a saída simulada. O simulador usa capacidades de um JBL e MTU de 679 bytes. Verifica quadros LDAC em SQ e HQ, sem capturar ou reproduzir áudio do PC. Seus números não medem o enlace Bluetooth do Sony.

## Comandos

```powershell
.\target\debug\bluecaster-native.exe status
.\target\debug\bluecaster-core.exe --native-a2dp status
```

`status` consulta o Windows e o estado do processo local. O código de saída 0 em `status` indica um fluxo informado como ativo pelo codificador. O código 1 indica ausência, desconexão, espera ou falha. Argumentos inválidos retornam 2. Uma sessão ativa pode conter silêncio. Os dados em `%LOCALAPPDATA%\BlueCaster\native-a2dp\LdacA2dp\status` expiram após cinco segundos. A trava indica que há um processo usando a pasta. O arquivo de estado é local, contém o endereço no nome e não autentica o remetente nem comprova entrega no fone.

`export-config <novo-arquivo>` grava uma cópia do perfil SQ fora de ProgramData, sem substituir arquivos existentes. Escolha uma pasta privada. O JSON contém o endereço Bluetooth do fone. A sessão não exige exportação.

### Uso futuro em uma máquina de laboratório qualificada

Somente depois da validação e assinatura do driver, coloque o `bluecaster-xm5-engine.exe` compilado junto do cliente do mesmo build. Com uma única unidade WH-1000XM5 pareada e conectada no Windows, use um terminal sem elevação. Execute `bluecaster-native run` para SQ ou `bluecaster-native run --hq` para HQ. Os mesmos comandos funcionam como argumentos após `bluecaster-core --native-a2dp`. O aplicativo que reproduz música deve enviar o áudio à saída experimental do XM5. Encerre com Ctrl+C. A CLI não faz reconexão automática.

Antes de uso doméstico, valide as permissões efetivas de leitura de PCM e controle entre usuários, o carregamento com as proteções do Windows ativas, o áudio recebido, volume e botões, HFP, reconexão, suspensão e reversão. Compare os drivers antes e depois. Exercite periféricos BLE e Classic e outro fone A2DP durante o fluxo. Nenhum desses resultados pode ser inferido apenas do INF ou da simulação.

## Origem e distribuição

A base nativa é [ldac-a2dp-windows em b616e01](https://github.com/yariktop133/ldac-a2dp-windows/tree/b616e01a514af840e99d454051175b4a50518f54), sob Apache-2.0. O [relato público do XM5](https://github.com/yariktop133/ldac-a2dp-windows/pull/4) descreve outro computador. O build adapta uma cópia temporária do código, muda os perfis, a identificação do driver e a entrada do codificador e exclui o serviço e o instalador de origem. Consulte [LICENSE](https://github.com/yariktop133/ldac-a2dp-windows/blob/b616e01a514af840e99d454051175b4a50518f54/LICENSE), [NOTICE](https://github.com/yariktop133/ldac-a2dp-windows/blob/b616e01a514af840e99d454051175b4a50518f54/NOTICE), as [licenças do BlueCaster](../../THIRD_PARTY_LICENSES.md) e as [condições da Sony para produtos com LDAC](https://www.sony.co.jp/en/Products/LDAC/aosp/). Esta branch publica apenas o código-fonte da integração.
