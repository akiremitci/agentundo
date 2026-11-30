/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: settings.ts
 * Author: Ahmet Kiremitci
 * Description: Turkish strings for the settings screen
 */

export const settings = {
    eyebrow: 'Tercihler',
    refresh: 'Yenile',
    refreshing: 'Yenileniyor…',
    browserPreviewNote:
        'Masaüstü arka ucu bağlı değil; sürüm ve veri klasörü bilgileri önizleme değerleridir.',
    themeTitle: 'Renk teması',
    themeLegend: 'Bir tema seçin',
    themeHint: 'Hem burada hem üst çubuktaki anahtarda hemen uygulanır ve bu makinede saklanır.',
    languageTitle: 'Arayüz dili',
    languageLegend: 'Bir dil seçin',
    languageHint: 'Hem burada hem üst çubuktaki seçicide hemen uygulanır ve bu makinede saklanır.',
    appInfoTitle: 'Uygulama bilgileri',
    appInfoLoading: 'Uygulama bilgileri yükleniyor…',
    appInfoErrorTitle: 'Uygulama bilgileri okunamadı',
    productName: 'Ürün',
    version: 'Sürüm',
    tauriVersion: 'Tauri çalışma zamanı',
    tauriUnavailable: 'Bildirilmedi',
    dataTitle: 'Veri klasörü',
    dataHint:
        'AgentUndo veritabanını ve anlık görüntülerini burada tutar. Bu ekran yalnızca konumu bildirir; hiçbir şey oluşturmaz veya değiştirmez.',
    dataLoading: 'Veri klasörü çözümleniyor…',
    dataErrorTitle: 'Veri klasörü okunamadı',
    dataPath: 'Yol',
    dataState: 'Durum',
    dataPresent: 'Mevcut',
    dataMissing: 'Yok',
    dataMissingHint:
        'Klasör diskte yok. AgentUndo onu ilk kez veri yazdığında oluşturur; bu ekranı açmak hiçbir şey oluşturmaz.',
    retry: 'Yeniden dene',
    policyTitle: 'Güvenlik korumaları',
    policyIntro:
        'Her uygulama aynı denetimlerden geçer. AgentUndo içindeki hiçbir ekran veya tercih bu korumaları kapatamaz.',
    policyConfirm: 'Açık onay: bir plan ancak incelediğinizi onayladıktan sonra uygulanır.',
    policyFingerprint:
        'Parmak izi denetimi: uygulama, önizlediğiniz planın parmak izine bağlıdır ve plan bu arada değiştiyse reddedilir.',
    policyResolutions:
        'Dosya bazında çakışmalar: her çakışan dosya ayrı ayrı, mevcut içeriği koru, yine de geri yükle veya iptal et olarak çözülür.',
    policyFooter:
        'Bu korumaları bu ekran değil, arka uç uygular. Hiçbir ayar, anahtar veya tercih bunları zayıflatmaz.',
    monitorTitle: 'Arka plan izleme',
    monitorHint:
        'AgentUndo pencere kapalıyken de izlemeye devam eder ve sistem tepsisinde kalır. Pencereyi kapatmak onu gizler; tepside çıkmak süreci durdurur.',
    monitorLoading: 'İzleme durumu okunuyor…',
    monitorErrorTitle: 'İzleme durumu okunamadı',
    monitorState: 'Durum',
    monitorActive: 'Etkin',
    monitorPaused: 'Duraklatıldı',
    monitorWatcher: 'Dosya izleyici',
    monitorOn: 'Açık',
    monitorOff: 'Kapalı',
    monitorWatchedProjects: 'İzlenen projeler',
    monitorLastRecorded: 'Son kayıt',
    monitorWatcherErrorTitle: 'Dosya izleyici hatası',
    monitorPause: 'İzlemeyi duraklat',
    monitorResume: 'İzlemeye devam et',
    watcherLabel: 'Proje dosyalarını izle (deneysel)',
    watcherHint:
        'Varsayılan olarak kapalıdır. Açıldığında, AgentUndo çalışırken yapılan değişiklikler ajanı bilinmeyen change set olarak kaydedilir; çünkü dosya olayı ajan kimliği taşımaz. Derleme çıktıları ve iç durum klasörleri yok sayılır.',
    pauseHint:
        'Duraklatıldığında yeni bir kayıt yapılmaz. Kaydedilmiş geçmiş asla değiştirilmez veya silinmez; başlamış bir kayıt işleminin tamamlanmasına izin verilir. Duraklama sırasında yapılan değişiklikler geriye dönük olarak yeniden oluşturulmaz: devam ettikten sonra bir dosyanın gözlenen ilk değişikliği, son kaydedilen revizyonuyla karşılaştırılır; böylece gerçek güncel fark o anda kaydedilir ve geçmiş hiç kimsenin yapmadığı bir değişikliği iddia etmez.',
    startupTitle: 'Oturum açılışında başlat',
    startupHint:
        'Oturum açtığınızda AgentUndo otomatik başlar. Önce sistem tepsisi açılır; siz açmadıkça pencere gösterilmez.',
    startupLoading: 'Otomatik başlatma durumu okunuyor…',
    startupErrorTitle: 'Otomatik başlatma durumu okunamadı',
    autostartLabel: 'AgentUndo oturum açılışında başlasın',
    autostartUnsupported: 'Otomatik başlatma bu platformda desteklenmiyor. Ayar değiştirilmedi.',
    integrationsTitle: 'Yapay zekâ aracı entegrasyonları',
    integrationsHint:
        'Her adaptör bağımsız ve salt okunurdur. AgentUndo yalnızca aracın zaten yazdığı veriyi okur; araç yapılandırmasını değiştirmez, eklenti veya hook kurmaz. Eksik ya da bozuk bir araç diğerlerini engellemez.',
    integrationsLoading: 'Araç adaptörleri okunuyor…',
    integrationsErrorTitle: 'Araç adaptörleri okunamadı',
    integrationsEmpty: 'Bu derlemede paketlenmiş araç adaptörü yok.',
    integrationsEnabled: 'Etkin',
    integrationsDisabled: 'Devre dışı',
    integrationsInstalled: 'Kurulu',
    integrationsNotInstalled: 'Bulunamadı',
    integrationsVersion: 'Sürüm',
    integrationsLastEvent: 'Son olay',
    integrationsNoEvent: 'Henüz olay yok',
    integrationsError: 'Son hata',
    integrationsNote: 'Not',
    integrationsSetup: 'Kurulum',
    integrationsCapabilities: 'Yetenekler',
    integrationsNoSetup: 'Kurulum adımı yok.',
    integrationsToggleFailed: 'Adaptör anahtarı değiştirilemedi',
    integrationsLiveEvents: 'Canlı olaylar',
    integrationsAwaitingEvents: 'Aracın bir olay bildirmesi bekleniyor.',
    integrationsClearEvents: 'Temizle',
    integrationStatus: {
        supported: 'Destekleniyor',
        partial: 'Kısmi',
        unsupported: 'Desteklenmiyor',
    },
    capability: {
        'tool-detection': 'Araç algılama',
        'agent-detection': 'Ajan algılama',
        'subagent-detection': 'Alt ajan algılama',
        'model-detection': 'Model algılama',
        'provider-detection': 'Sağlayıcı algılama',
        'router-detection': 'Yönlendirici algılama',
        'session-detection': 'Oturum algılama',
        'task-detection': 'Görev algılama',
        'file-changes': 'Dosya değişiklikleri',
        'model-changes': 'Model değişimleri',
        'agent-changes': 'Ajan değişimleri',
        'run-state': 'Çalışma durumu',
        'token-usage': 'Token kullanımı',
        'realtime-events': 'Gerçek zamanlı olaylar',
    },
};
