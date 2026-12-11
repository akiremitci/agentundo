/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: sections.ts
 * Author: Ahmet Kiremitci
 * Description: Turkish strings for the page titles and descriptions
 */

export const sections = {
    live: {
        title: 'AI Komuta Merkezi',
        description:
            'Bu makinede kaydedilen AI araçları, ajanları, modelleri ve geri yükleme olayları için canlı görünüm.',
    },
    dashboard: {
        title: 'Kontrol Paneli',
        description:
            'İzlenen projelere, son ajan etkinliğine ve geri yükleme hazırlığına tek yerden bakın.',
    },
    projects: {
        title: 'Projeler',
        description:
            'Yerel depoları kaydedin ve AgentUndo’nun koruduğu proje kayıtlarını gözden geçirin.',
    },
    activity: {
        title: 'Etkinlik Geçmişi',
        description: 'İzlenen tüm ajan işlemlerini ve değiştirdikleri dosyaları sırayla inceleyin.',
    },
    recovery: {
        title: 'Geri Yükleme',
        description:
            'Anlık görüntü alın, deneme çalıştırmasıyla önizleyin ve uygulamadan önce sonucu doğrulayın.',
    },
    review: {
        title: 'YZ İncelemesi',
        description:
            'Ajan değişikliklerinin otomatik incelemelerini okuyun. YZ kullanımı isteğe bağlıdır ve izninizi gerektirir.',
    },
    improvement: {
        title: 'Kod İyileştirme',
        description:
            'Kapsamı belirli iyileştirme önerilerini inceleyin ve hangilerinin uygulanacağına karar verin.',
    },
    standards: {
        title: 'Standart Uyumu',
        description:
            'Bir projenin AgentUndo geliştirme standartlarına uyup uymadığını kontrol edin.',
    },
    providers: {
        title: 'YZ Sağlayıcıları',
        description:
            'Yerel ve ücretsiz YZ sağlayıcılarını yapılandırın. Açık izin olmadan hiçbir sağlayıcıya bağlanılmaz.',
    },
    settings: {
        title: 'Ayarlar',
        description:
            'Temayı ve arayüz dilini ayarlayın, veri klasörünü inceleyin ve güvenlik korumalarını gözden geçirin.',
    },
    eyebrow: 'Standartlar',
    scan: 'Tara',
    scanning: 'Taranıyor…',
    refresh: 'Yenile',
    refreshing: 'Yenileniyor…',
    browserPreviewNote:
        'Masaüstü arka ucu bağlı değil; standart tarama sonuçları önizleme değerleridir.',
    projectTitle: 'Proje',
    projectHint: 'Taranacak kayıtlı bir proje seçin.',
    summaryTitle: 'Özet',
    scannedFiles: 'İncelenen dosyalar',
    skippedFiles: 'Atlanan dosyalar',
    errors: 'Hatalar',
    warnings: 'Uyarılar',
    truncated: 'Rapor limit tarafından kısaltıldı',
    noFindings: 'Sapma bulunamadı.',
    findingsTitle: 'Bulgular',
    findingsEmpty: 'Tarama seçilen proje için hiç sapma bulmadı.',
    ruleCatalogTitle: 'Kural kataloğu',
    ruleCatalogHint:
        'Aşağıdaki dört kural, AgentUndo ile gelen varsayılan profildir. Eksik bir kural seti üzerindeki bir yüzde, ne denetlendiğini abartır, bu yüzden genel bir uyum puanı gösterilmez.',
    rulesNotChecked:
        'Bu tarama aşağıdaki AgentUndo standartlarını denetlemez: git commit mesajı biçimi (Conventional Commits), dil kuralları, otomatik üretilen dosyalardaki dosya başlıkları ve sahiplik/geçiş kuralları.',
    scanErrorTitle: 'Standart tarama okunamadı',
    retry: 'Yeniden dene',
};
