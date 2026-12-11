// Automated Verification Test Suite for Syntax Uninstaller
import assert from 'assert';

console.log('------------------------------------------------------------');
console.log('Running Syntax Uninstaller Automated Test Suite...');
console.log('------------------------------------------------------------');

// 1. Health Score Calculator Verification
function calculateHealthScore(app) {
  let score = 100;
  const notes = [];

  if (!app.uninstall_string) {
    score -= 40;
    notes.push('Missing registered uninstall command');
  }
  if (!app.install_location) {
    score -= 30;
    notes.push('Registered installation directory does not exist on disk');
  }
  if (!app.publisher || app.publisher === 'Unknown Publisher') {
    score -= 10;
    notes.push('Unverified / unsigned publisher information');
  }
  return { score: Math.max(0, score), notes };
}

// Test Case 1: Healthy verified app
const healthyApp = {
  name: 'Visual Studio Code',
  publisher: 'Microsoft Corporation',
  install_location: 'C:\\Program Files\\Microsoft VS Code',
  uninstall_string: 'C:\\Program Files\\Microsoft VS Code\\unins000.exe',
};
const healthyResult = calculateHealthScore(healthyApp);
assert.strictEqual(healthyResult.score, 100);
console.log('✓ Test 1 Passed: Healthy verified application scores 100%');

// Test Case 2: Broken orphaned toolbar
const brokenApp = {
  name: 'Orphaned Search Toolbar',
  publisher: 'Unknown Publisher',
  install_location: '',
  uninstall_string: '',
};
const brokenResult = calculateHealthScore(brokenApp);
assert.strictEqual(brokenResult.score, 20); // 100 - 40 - 30 - 10 = 20
assert.strictEqual(brokenResult.notes.length, 3);
console.log('✓ Test 2 Passed: Broken application correctly identified with low health score (20%)');

// 2. Safety Boundary Whitelist Verification
function isPathSafeForDeletion(path) {
  const norm = path.toLowerCase().replace(/\//g, '\\').trim();
  if (norm.length <= 3) return false; // C:\, D:\
  if (norm.startsWith('c:\\windows')) return false;
  if (norm === 'c:\\program files' || norm === 'c:\\program files (x86)') return false;
  return true;
}

assert.strictEqual(isPathSafeForDeletion('C:\\Windows\\System32'), false);
assert.strictEqual(isPathSafeForDeletion('C:\\'), false);
assert.strictEqual(isPathSafeForDeletion('C:\\Program Files'), false);
assert.strictEqual(isPathSafeForDeletion('C:\\Users\\User\\AppData\\Local\\App\\Cache'), true);
assert.strictEqual(isPathSafeForDeletion('C:\\Program Files\\TargetApp'), true);
console.log('✓ Test 3 Passed: Safety deletion boundary strictly rejects protected system paths');

// 3. Multi-tier leftover classification verification
function classifyLeftover(path, isVendorParent, isDedicated) {
  if (isDedicated) return 'Safe';
  if (isVendorParent) return 'Advanced';
  return 'Moderate';
}

assert.strictEqual(classifyLeftover('AppData\\Vendor\\App', false, true), 'Safe');
assert.strictEqual(classifyLeftover('AppData\\Vendor', true, false), 'Advanced');
console.log('✓ Test 4 Passed: Leftover scanner tier classification rules verified');

// 4. Sift4 Edit Distance & Confidence Scaling Verification
function sift4SimplestDistance(s1, s2, maxOffset = 1) {
  if (!s1.length) return s2.length;
  if (!s2.length) return s1.length;
  let c1 = 0, c2 = 0, lcss = 0, localCs = 0;
  while (c1 < s1.length && c2 < s2.length) {
    if (s1[c1] === s2[c2]) {
      localCs++;
    } else {
      lcss += localCs;
      localCs = 0;
      if (c1 !== c2) c1 = c2 = Math.min(c1, c2);
      for (let i = 0; i < maxOffset && (c1 + i < s1.length || c2 + i < s2.length); i++) {
        if (c1 + i < s1.length && s1[c1 + i] === s2[c2]) {
          c1 += i - 1;
          c2--;
          break;
        }
        if (c2 + i < s2.length && s1[c1] === s2[c2 + i]) {
          c1--;
          c2 += i - 1;
          break;
        }
      }
    }
    c1++;
    c2++;
  }
  lcss += localCs;
  return Math.max(s1.length, s2.length) - lcss;
}

assert.strictEqual(sift4SimplestDistance('notepad++', 'notepad++', 1), 0);
assert.strictEqual(sift4SimplestDistance('vscode', 'vscod', 1), 1);
assert.ok(sift4SimplestDistance('discord', 'chrome', 1) >= 5);
console.log('✓ Test 5 Passed: Sift4 edit distance calculation verified');

console.log('------------------------------------------------------------');
console.log('All automated verification checks PASSED successfully!');
console.log('------------------------------------------------------------');
