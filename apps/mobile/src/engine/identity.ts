// How the app introduces itself to OAuth servers. The redirect scheme must be the client URI's
// host reversed (MSC2966), and is registered in app.json's `scheme`. The desktop's CLIENT_URI is
// the same placeholder; both change once the project has a site. The name says the platform: it
// names the session in the server's list and on other devices, apart from the desktop's.

import { Platform } from 'react-native';

export const CLIENT_NAME = Platform.OS === 'ios' ? 'Better Matrix iOS' : 'Better Matrix Android';

export const CLIENT_URI = 'https://example.org/better-matrix';

export const OAUTH_REDIRECT = 'org.example.bettermatrix:/oauth';
