<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/banner-tr-dark.svg">
  <img src="docs/img/banner-tr-light.svg" alt="pdm-mcp" width="100%">
</picture>

<p align="center">
  <a href="README.md">English</a> &lrm;·&lrm;
  <a href="README.fa.md">فارسی</a> &lrm;·&lrm;
  <a href="README.ar.md">العربية</a> &lrm;·&lrm;
  <a href="README.de.md">Deutsch</a> &lrm;·&lrm;
  <b>Türkçe</b>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache%202.0-2F7BF5" alt="License: Apache 2.0"></a>
  <a href="https://persiandownloadmanager.com/tr"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-2F7BF5" alt="Windows 10 and 11"></a>
  <a href="https://modelcontextprotocol.io"><img src="https://img.shields.io/badge/MCP-server-2F7BF5" alt="MCP server"></a>
</p>

# Yapay zekâ asistanıyla indirme (MCP)

Codex veya Claude ile sohbette “bunu indir” yazın ve bağlantıyı yapıştırın. Gerisini PDM halleder.

`pdm-mcp`, Codex, Claude ve Cursor uygulamalarını Windows için bir indirme yöneticisi olan [Persian Download Manager](https://persiandownloadmanager.com/tr) (PDM) ile bağlar. 3.11 sonrasındaki ilk sürümden itibaren PDM ile birlikte gelir; ayrıca kurmanız gerekmez.

## Neler isteyebilirsiniz?

| İş | Örnek |
|---|---|
| Dosya indirme | “Bunu indir” |
| Video kalitesi seçme | “Bu videoyu 720p indir” |
| Oynatma listesi ekleme | “Bu oynatma listesinin ilk 10 videosunu ekle” |
| İlerlemeyi görme | “İndirmem ne durumda?” |
| Duraklatma veya sürdürme | “Tüm indirmeleri duraklat” |
| Hızı sınırlama | “İndirme hızı 2 MB/sn’yi geçmesin” |

Oynatma listesi ekleme yalnızca indirmelerin sormadan başlamasına izin verdiğinizde çalışır.

## İki dakikada kurulum

### 1. MCP'yi açın

PDM'de “Ayarlar → MCP / yapay zekâ” sayfasına gidin ve “Yapay zekâ asistanları indirme ekleyebilsin (MCP)” seçeneğini açın.

<p align="center"><img src="docs/img/mcp-on-tr.png" alt="MCP'yi açın" width="680"></p>

### 2. Uygulamanızı bağlayın

Listeden uygulamayı seçin ve “PDM + uygulama adı”nın yanındaki anahtarı açın. Ayarları PDM kendisi yazar; hiçbir şey kopyalamanız gerekmez. Klasik görünümde bunun yerine “Bağlan” düğmesine tıklayın.

PDM uygulamanın açık olduğunu söylerse uygulamayı tamamen kapatın ve yeniden deneyin.

“Bu bilgisayarda bulunamadı” yazıyorsa “Kurulumu kopyala”ya tıklayın ve metni o uygulamanın MCP ayarlarına yapıştırın.

<p align="center"><img src="docs/img/mcp-connect-tr.png" alt="Uygulamanızı bağlayın" width="680"></p>

### 3. Uygulamayı kapatıp yeniden açın

Yapay zekâ uygulaması yeni bağlantıyı yalnızca açılırken görür. Uygulamayı tamamen kapatın, yeniden açın ve yeni bir sohbet başlatın.

### 4. Ne indirmek istediğinizi söyleyin

Bağlantıyı gönderin ve kısaca yazın:

- Bunu indir
- Bu videoyu 720p indir
- İndirmem ne durumda?

Uygulama, PDM'yi kullanmasına izin verip vermediğinizi sorabilir. Bağlantının gönderilmesi için izin verin.

Uygulama PDM'yi kullanmazsa adını da yazın: “Bunu PDM ile indir”.

### 5. İndirmeyi onaylayın

PDM dosya adını, boyutunu ve kaydedileceği yeri gösterir. Doğruysa “İndirmeyi başlat”a tıklayın. Siz onaylamadan hiçbir şey indirilmez.

<p align="center"><img src="docs/img/mcp-confirm-tr.png" alt="İndirmeyi onaylayın" width="520"></p>

### Her seferinde sorulmasın mı istiyorsunuz?

“İndirmeleri bana sormadan başlat” seçeneğini açın. Bir program dosyasıyla biten bağlantılar yine de önce size gösterilir.

### Bağlantıyı kesme

Aynı anahtarı kapatın (klasik görünümde “Bağlantıyı kes”) ya da ilk seçeneği kapatın; böylece hiçbir asistan PDM'yi kullanamaz.

## Kontrol sizde

- Siz açana kadar kapalıdır.
- Siz kapatmadıkça PDM her bağlantıyı önce size gösterir.
- Asistan dosya silemez, dosya çalıştıramaz ve kayıt yerini seçemez.
- Doğrudan bilgisayarınıza veya özel bir ağa giden bağlantılar reddedilir.

## Geliştiriciler için

- [Başvuru](docs/REFERENCE.md): tüm araçlar, sınırlar, ayarlar, derleme ve testler (İngilizce)
- [Protokol](PROTOCOL.md): MCP yöntemleri ve PDM iletileri (İngilizce)
- [Güvenlik](SECURITY.md): tehdit modeli ve sorun bildirme (İngilizce)

## Lisans ve emeği geçen

Geliştiren: Reza HosseiniZadeh. Bu depoda yalnızca MCP sunucusu bulunur; PDM uygulamasının kendisi açık kaynak değildir.

Kod [Apache Lisansı 2.0](LICENSE) ile yayımlanır. Ticari ürünler dahil olmak üzere kullanabilir, değiştirebilir ve dağıtabilirsiniz. Kodu veya ondan türettiğiniz bir şeyi dağıtırsanız lisansı ekleyin, telif hakkı bildirimlerini koruyun, değiştirdiğiniz dosyaları belirtin ve geliştiricinin adını içeren [NOTICE](NOTICE) metnini aktarın.
