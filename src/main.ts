import './app.css';
import { mount } from 'svelte';
import MainApp from './windows/MainApp.svelte';

const target = document.getElementById('app');
if (target) {
  mount(MainApp, { target });
}
