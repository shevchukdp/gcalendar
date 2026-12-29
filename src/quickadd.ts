import './app.css';
import { mount } from 'svelte';
import QuickAddApp from './windows/QuickAddApp.svelte';

const target = document.getElementById('app');
if (target) {
  mount(QuickAddApp, { target });
}
