/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: providers.ts
 * Author: Ahmet Kiremitci
 * Description: English strings for the AI providers screen
 */

export const providers = {
    browserPreviewNote:
        'The desktop backend is not attached; provider configuration can only be changed in the desktop shell.',
    listTitle: 'Configured providers',
    listHint:
        'API keys are kept in the operating system keychain and are never written to the database.',
    empty: 'No provider is configured yet. Add a local Ollama endpoint or a compatible API.',
    emptyTitle: 'No providers configured',
    addTitle: 'Provider',
    addHint:
        'Use a free or local model. A paid provider is never contacted without your confirmation.',
    label: 'Label',
    labelPlaceholder: 'For example Local Ollama',
    kind: 'Kind',
    baseUrl: 'Base URL',
    baseUrlPlaceholder: 'http://127.0.0.1:11434',
    defaultModel: 'Default model',
    enabled: 'Enabled',
    disabled: 'Disabled',
    isLocal: 'Local endpoint',
    requiresKey: 'Requires an API key',
    apiKey: 'API key',
    apiKeyPlaceholder: 'Write-only; leave blank to keep the stored key',
    apiKeyStored: 'A key is stored in the keychain.',
    apiKeyMissing: 'No key is stored.',
    clearKey: 'Remove the stored key',
    save: 'Save provider',
    saving: 'Saving…',
    create: 'Add provider',
    delete: 'Delete provider',
    deleting: 'Deleting…',
    deleteConfirm: 'Delete this provider? Its review history stays readable.',
    refreshModels: 'Refresh models',
    refreshing: 'Refreshing…',
    modelsTitle: 'Declared models',
    modelsHint: 'Only models declared here can be selected for a review.',
    noModels: 'No model is declared yet. Refresh the list or add one manually.',
    modelName: 'Model',
    verifiedFree: 'Free',
    contextWindow: 'Context window',
    addModel: 'Add model',
    removeModel: 'Remove',
    saveModels: 'Save models',
    modelsSaved: 'Model list saved.',
    kindOllama: 'Ollama',
    kindOpenAiCompatible: 'OpenAI-compatible API',
    kindOpenRouter: 'OpenRouter',
    errorTitle: 'The provider change failed',
    loadError: 'Providers could not be read',
    retry: 'Retry',
    freeNote:
        'Only mark a model free when you are sure it does not charge. An unverified model asks for explicit approval before a review starts.',
    availabilityUnknown: 'Availability not verified',
    availabilityHint:
        'AgentUndo does not probe provider endpoints in the background. Connection state is unknown until a review or model refresh verifies it.',
    statusLabel: 'Status',
    endpointLabel: 'Endpoint',
    modelsCount: '{count} models',
    localBadge: 'Local',
    externalBadge: 'External',
    keyRequired: 'API key required',
    keyNotRequired: 'No API key',
    providerDetails: 'Provider details',
    configurationTitle: 'Configuration',
    configurationHint: 'Provider identity, endpoint, and model defaults.',
    securityTitle: 'Access and security',
    securityHint: 'API keys are write-only and stored in the operating system keychain.',
    modelListLabel: 'Model list',
};
