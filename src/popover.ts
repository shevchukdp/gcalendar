import './app.css';
import { mount } from 'svelte';
import PopoverApp from './windows/PopoverApp.svelte';

const target = document.getElementById('app');
if (target) {
  mount(PopoverApp, { target });
}
